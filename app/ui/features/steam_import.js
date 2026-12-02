// Profiles > Import from Steam: bring a Steam Input layout's button bindings into one of the
// four profiles.
// Rust side: app/src-tauri/src/features/steam_import.rs (list_steam_layouts, preview_steam_layout,
// import_steam_layout). Steam's files are only read, never changed.
(() => {
  const { invoke } = Studio;
  let layouts = [];
  let labels = {}; // button id -> friendly name
  let profiles = [];
  let selected = null; // layout path
  let preview = null;
  let type = "triton"; // "triton" | "neptune" | "all"

  const css = document.createElement("style");
  css.textContent = `
    .si-grid { display: grid; grid-template-columns: minmax(260px, 1fr) minmax(300px, 1.4fr); gap: var(--page-gap); align-items: start; }
    @media (max-width: 1100px) { .si-grid { grid-template-columns: 1fr; } }
    .si-tools { display: flex; gap: var(--sp-2) var(--sp-3); flex-wrap: wrap; align-items: center; }
    .si-tools input[type=search] { flex: 1; min-width: 160px; box-sizing: border-box; padding: 0 12px; font: inherit; }
    .si-list { display: flex; flex-direction: column; gap: var(--sp-1); max-height: 60vh; overflow: auto; }
    .si-list:empty { display: none; }
    .si-item { text-align: left; height: auto; padding: var(--sp-2) var(--sp-4); min-height: 56px; border-radius: var(--r-card); display: block; width: 100%; white-space: normal; line-height: 20px; overflow-wrap: anywhere;
      background: var(--md-surface-container-high); color: var(--md-on-surface); }
    .si-item.on { background: var(--md-secondary-container); color: var(--md-on-secondary-container); }
    .si-item small { display: block; opacity: 0.75; font-size: var(--fs-xs); line-height: var(--lh-xs); margin-top: 2px; }
    .si-rows { display: grid; grid-template-columns: auto auto minmax(0, 1fr); gap: var(--sp-2) var(--sp-3); align-items: baseline; font-size: var(--fs-md); line-height: var(--lh-md); }
    .si-rows .arrow { color: var(--text-help); font-size: var(--fs-sm); }
    .si-rows .src { color: var(--text-help); font-size: var(--fs-xs); line-height: var(--lh-xs); }
    .si-skip b { color: var(--text-label); font-weight: 600; }
    #si-empty:empty { display: none; }
    .si-warn { padding: var(--sp-3) var(--sp-4); border-radius: var(--r-card); background: var(--md-tertiary-container); color: var(--md-on-tertiary-container); font-size: var(--fs-sm); line-height: var(--lh-sm); }
    /* Settings-style rows: label left, control right, then the Import button. */
    .si-actions { display: grid; gap: 0; }
    .si-actions #si-go { justify-self: start; margin-top: var(--sp-3); }
    #si-detail h3, #si-detail h4 { margin: 0; }
    #si-detail h4 { margin-top: var(--sp-2); font: 700 var(--fs-md)/var(--lh-md) var(--md-font); color: var(--text-label); }
  `;
  document.head.append(css);

  const pane = Studio.addTab({
    id: "import",
    title: "Import",
    onShow: refresh,
    html: `
      <div class="card">
        <p class="hint">Bring button bindings from a Steam Input layout into one of your profiles. The Studio only reads
          Steam's files; nothing in Steam is changed. Sticks, pads that move the mouse, gyro and action sets are not
          imported. The preview tells you exactly what will and won't come across.</p>
      </div>
      <div class="si-grid">
        <div class="card">
          <div class="si-tools">
            <input type="search" id="si-search" placeholder="Search layouts or games" aria-label="Search layouts">
            <span class="seg" id="si-type">
              <button data-t="triton" class="on">Steam Controller</button>
              <button data-t="neptune">Steam Deck</button>
              <button data-t="all">All</button>
            </span>
          </div>
          <div class="si-list" id="si-list"></div>
          <div class="si-skip" id="si-empty"></div>
        </div>
        <div class="card" id="si-detail"><div class="si-skip">Pick a layout on the left to see what it would change.</div></div>
      </div>
      <div class="play-status" id="si-status"></div>`,
  });
  const $ = (id) => pane.querySelector(`#${id}`);

  const esc = Studio.esc;
  const status = (t, kind = "") => { const el = $("si-status"); el.textContent = t; el.className = `play-status ${kind}`; };

  function friendly(id) {
    if (labels[id]) return labels[id];
    if (id.startsWith("Key:")) return `${id.slice(4).replace(/^Key|^Digit/, "")} key`;
    if (id.startsWith("Mouse:")) {
      const m = id.slice(6);
      return m === "WheelUp" ? "Scroll wheel up" : m === "WheelDown" ? "Scroll wheel down" : `${m} mouse button`;
    }
    return id;
  }

  function typeName(t) {
    return t === "controller_triton" ? "Steam Controller" : t === "controller_neptune" ? "Steam Deck" : (t || "unknown").replace("controller_", "");
  }

  function visible() {
    const q = $("si-search").value.trim().toLowerCase();
    return layouts.filter((l) =>
      (type === "all" || (type === "triton" ? l.controller_type === "controller_triton" : l.controller_type === "controller_neptune")) &&
      (!q || `${l.name} ${l.game}`.toLowerCase().includes(q)));
  }

  function renderList() {
    const list = $("si-list");
    list.innerHTML = "";
    const v = visible();
    $("si-empty").textContent = v.length ? "" :
      layouts.length ? "No layouts match. Try another filter or search." : "No Steam layouts were found on this PC.";
    for (const l of v) {
      const b = document.createElement("button");
      b.className = `si-item${l.path === selected ? " on" : ""}`;
      const when = l.modified ? `, changed ${new Date(l.modified * 1000).toLocaleDateString()}` : "";
      b.innerHTML = `${esc(l.name)}<small>${esc(l.game)} (${esc(typeName(l.controller_type))})${esc(when)}</small>`;
      b.onclick = () => select(l.path);
      list.append(b);
    }
  }

  async function select(path) {
    selected = path;
    renderList();
    $("si-detail").innerHTML = `<div class="si-skip">Reading layout…</div>`;
    try {
      preview = await invoke("preview_steam_layout", { path });
      renderDetail();
    } catch (e) {
      preview = null;
      $("si-detail").innerHTML = `<div class="si-skip">${esc(String(e))}</div>`;
    }
  }

  function renderDetail() {
    const p = preview;
    const d = $("si-detail");
    const rows = p.mapped.map((m) =>
      `<span>${esc(friendly(m.from))}</span><span class="arrow">now acts as</span><span>${esc(friendly(m.to))}<br><span class="src">${esc(m.source)}</span></span>`).join("");
    const skipped = p.skipped.map((s) => `<div class="si-skip"><b>${esc(s.what)}</b>: ${esc(s.why)}</div>`).join("");
    d.innerHTML = `
      <h3>${esc(p.name)}</h3>
      ${p.warning ? `<div class="si-warn">${esc(p.warning)}</div>` : ""}
      <div class="si-skip"><b>${p.mapped.length}</b> ${p.mapped.length === 1 ? "button" : "buttons"} will be changed${
        p.unchanged ? `, and ${p.unchanged} more already do what the layout says` : ""}.</div>
      ${p.mapped.length ? `<div class="si-rows">${rows}</div>` : ""}
      ${p.skipped.length ? `<h4>Left out (${p.skipped.length})</h4>${skipped}` : ""}
      <div class="si-actions">
        <label class="opt">Import into
          <select id="si-profile">${profiles.map((q) => `<option value="${q.index}">${esc(q.name)}</option>`).join("")}</select>
        </label>
        <label class="opt switch"><input type="checkbox" id="si-rename"><span>Rename the profile to this layout's name</span></label>
        <label class="opt switch"><input type="checkbox" id="si-keep"><span>Keep the profile's current remaps</span></label>
        <button class="primary" id="si-go" ${p.mapped.length ? "" : "disabled"}>Import</button>
      </div>`;
    const sel = d.querySelector("#si-profile");
    sel.value = String(profiles.find((q) => q.active)?.index ?? 0);
    d.querySelector("#si-go").onclick = doImport;
  }

  async function doImport() {
    const d = $("si-detail");
    const index = Number(d.querySelector("#si-profile").value);
    const name = profiles[index]?.name ?? `Profile ${index + 1}`;
    if (!d.querySelector("#si-keep").checked && !confirm(`Replace the remaps in "${name}" with this layout's?`)) return;
    try {
      const r = await invoke("import_steam_layout", {
        path: selected,
        profileIndex: index,
        rename: d.querySelector("#si-rename").checked,
        keepExisting: d.querySelector("#si-keep").checked,
      });
      status(`Imported ${r.imported} ${r.imported === 1 ? "remap" : "remaps"} into ${r.renamed ?? name}.`, "ok");
      await loadProfiles();
      renderDetail();
    } catch (e) {
      status(String(e), "err");
    }
  }

  async function loadProfiles() {
    try {
      const v = await invoke("list_profiles");
      profiles = v.profiles.map((q) => ({ index: q.index, name: q.name, active: q.index === v.active }));
    } catch { profiles = [0, 1, 2, 3].map((i) => ({ index: i, name: `Profile ${i + 1}`, active: i === 0 })); }
  }

  async function refresh() {
    try {
      const cat = await invoke("button_catalog");
      labels = Object.fromEntries(cat.map((b) => [b.id, b.label]));
    } catch { /* labels fall back to ids */ }
    await loadProfiles();
    try {
      layouts = await invoke("list_steam_layouts");
      status("");
    } catch (e) {
      status(String(e), "err");
    }
    renderList();
  }

  $("si-search").addEventListener("input", renderList);
  $("si-type").addEventListener("click", (e) => {
    const b = e.target.closest("button[data-t]");
    if (!b) return;
    type = b.dataset.t;
    $("si-type").querySelectorAll("button").forEach((x) => x.classList.toggle("on", x === b));
    renderList();
  });
})();
