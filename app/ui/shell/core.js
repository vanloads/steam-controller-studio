// Studio core: shared helpers, the navigation and the page registry. Each feature lives in
// ui/features/<name>.js and owns one pane, <main class="view-pane" id="<name>-view">: either
// static markup in index.html (registered with Studio.tab(...)) or built at runtime with
// Studio.addTab(...). Rust side: app/src-tauri/src/features/<name>.rs. Styling: style.css
// (Material Design 3 roles, --md-*) plus steam.css for the default SteamOS look.
//
// Where each pane shows up is decided here, in MAP, not by the features: a page in the side
// menu, or a sub-page of one (sub-pages are the tabs in the top bar, next to the page title).
window.Studio = (() => {
  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;
  const $ = (id) => document.getElementById(id);
  const onShow = {};
  const onHide = {};
  // Linux (WebKitGTK). WebView2 always says "Windows NT"; WebKitGTK's user agent may claim to be
  // a Mac, so test for Windows instead.
  const linux = !/Windows NT/.test(navigator.userAgent);

  // Sections -> pages -> sub-pages ([pane id, tab label]; the first one is the page itself).
  const MAP = [
    // The home page (live 3D controller + button mapping) sits on top, without a heading.
    [null, [
      { id: "remap-view", icon: "stadia_controller", label: "Controller",
        sub: [["remap-view", "Buttons"], ["radial-view", "Radial menu"]] },
    ]],
    ["Tune", [
      { id: "tuning-view", icon: "joystick", label: "Sticks", title: "Sticks & triggers" },
      { id: "trackpad-view", icon: "touch_app", label: "Trackpads" },
      { id: "gyro-view", icon: "screen_rotation_alt", label: "Gyro", title: "Gyro mouse" },
      { id: "haptics-view", icon: "vibration", label: "Haptics" },
      { id: "audio-view", icon: "graphic_eq", label: "Haptic audio", badge: "Experimental",
        title: "Haptic audio" },
    ]],
    ["Library", [
      { id: "games-view", icon: "sports_esports", label: "Games" },
      { id: "profiles-view", icon: "switch_account", label: "Profiles",
        sub: [["profiles-view", "Profiles"], ["import-view", "Import from Steam"]] },
      { id: "skinmaker-view", icon: "format_paint", label: "Skins", badge: "Untested", title: "Skin Maker" },
    ]],
    ["System", [
      { id: "settings-view", icon: "settings", label: "Settings",
        // Raw I/O is creator-only: its pane exists only when unlocked (features/raw_io.js).
        sub: [["settings-view", "General"], ["lighting-view", "Light"], ["diagnostics-view", "Diagnostics"], ["raw-io-view", "Raw I/O"]] },
    ]],
  ];
  const PAGE = {}; // pane id -> page
  const rail = document.querySelector(".tabs");
  MAP.forEach(([name, pages], i) => {
    if (name) {
      const h = document.createElement("div");
      h.className = "nav-head";
      h.textContent = name;
      h.style.setProperty("--o", i * 20 + 10);
      rail.append(h);
    }
    pages.forEach((p, j) => {
      p.order = i * 20 + 11 + j;
      p.sub ??= [[p.id, p.label]];
      p.last = p.id;
      for (const [id] of p.sub) PAGE[id] = p;
    });
  });

  // Keep the DOM in the order you see (section rank in --o), so Tab and arrow keys follow it.
  // Panes nobody placed in MAP get their own entry near the end (--o 90).
  let seq = 0;
  function arrange() {
    const kids = [...rail.children];
    kids.forEach((k) => (k.dataset.seq ??= String(seq++)));
    const rank = (k) => Number(k.style.getPropertyValue("--o") || (k.classList.contains("rail-brand") ? 0 : 90)) * 1000 + Number(k.dataset.seq);
    const sorted = [...kids].sort((a, b) => rank(a) - rank(b));
    if (sorted.some((k, i) => k !== kids[i])) rail.append(...sorted);
  }
  new MutationObserver(arrange).observe(rail, { childList: true });

  /** The side-menu entry for a pane's page (made the first time one of its panes exists). */
  function railButton(paneId, fallbackTitle) {
    let page = PAGE[paneId];
    if (!page) {
      const label = fallbackTitle || paneId;
      page = PAGE[paneId] = { id: paneId, icon: "extension", label, sub: [[paneId, label]], order: 90, last: paneId };
    }
    let btn = rail.querySelector(`.tab[data-tab="${page.id}"]`);
    if (!btn) {
      btn = document.createElement("button");
      btn.className = "tab";
      btn.dataset.tab = page.id;
      btn.dataset.title = page.title ?? page.label;
      btn.setAttribute("role", "tab");
      btn.style.setProperty("--o", page.order);
      btn.innerHTML = `<span class="indicator"><span class="icon">${page.icon}</span></span><span class="label">${page.label}${page.badge ? `<span class="nav-flag" title="${page.badge}" aria-label="${page.badge}"><svg class="lab-mark" viewBox="0 0 16 16" aria-hidden="true"><g transform="rotate(30 8 8)"><path class="lab-liquid" d="M6.1 7.4h3.8v3.9a1.9 1.9 0 0 1-3.8 0z"/><path class="lab-glass" d="M4.9 1.9h6.2M6.1 1.9v9.4a1.9 1.9 0 0 0 3.8 0V1.9"/></g><circle class="lab-bubble" cx="3.2" cy="5.6" r="1.25"/><circle class="lab-bubble small" cx="4.6" cy="2.4" r="0.85"/></svg></span>` : ""}</span>`;
      rail.append(btn);
    }
    return btn;
  }

  // Sub-page tabs live in the top bar, right after the page title.
  const subtabs = document.createElement("div");
  subtabs.className = "subtabs";
  subtabs.setAttribute("role", "tablist");
  $("page-title").after(subtabs);
  let current = document.querySelector(".view-pane:not([hidden])")?.id ?? "remap-view";

  function paint() {
    const page = PAGE[current];
    document.querySelectorAll(".tabs .tab").forEach((t) => t.classList.toggle("active", t.dataset.tab === page?.id));
    $("page-title").textContent = page ? page.title ?? page.label : "";
    const subs = (page?.sub ?? []).filter(([id]) => $(id));
    subtabs.hidden = subs.length < 2;
    subtabs.innerHTML = subs.length < 2 ? "" : subs.map(([id, label]) =>
      `<button class="subtab${id === current ? " active" : ""}" role="tab" data-sub="${id}" aria-selected="${id === current}">${label}</button>`).join("");
  }

  function show(paneId) {
    if (!$(paneId)) return;
    const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
    // No view transition on Linux: WebKitGTK 2.52 crashes in it (seen under WSLg).
    if (document.startViewTransition && !calm && !linux && current !== paneId) {
      // A quick second switch skips the first transition; that's fine, so don't report it.
      document.startViewTransition(() => swap(paneId)).ready.catch(() => {});
    } else swap(paneId);
  }

  function swap(paneId) {
    if (current && current !== paneId) onHide[current]?.();
    current = paneId;
    if (PAGE[paneId]) PAGE[paneId].last = paneId;
    document.querySelectorAll(".view-pane").forEach((p) => (p.hidden = p.id !== paneId));
    paint();
    onShow[paneId]?.();
  }

  /** Next / previous sub-page of the current page (dir = 1 or -1); the controller's bumpers use it. */
  function cycleSub(dir) {
    const subs = (PAGE[current]?.sub ?? []).filter(([id]) => $(id));
    if (subs.length < 2) return;
    const i = subs.findIndex(([id]) => id === current);
    show(subs[(i + dir + subs.length) % subs.length][0]);
  }

  document.addEventListener("click", (e) => {
    const s = e.target.closest(".subtab");
    if (s) return show(s.dataset.sub);
    const t = e.target.closest(".tab");
    if (t) show(PAGE[t.dataset.tab]?.last ?? t.dataset.tab);
  });

  /** A pane exists: give its page a side-menu entry and refresh the top bar. */
  function register(paneId, title) {
    railButton(paneId, title);
    paint();
  }
  document.querySelectorAll(".view-pane").forEach((p) => register(p.id));

  // M3 sliders: paint the active part of the track (CSS reads --pct).
  const fill = (r) => {
    const min = Number(r.min || 0), max = Number(r.max || 100);
    r.style.setProperty("--pct", `${((Number(r.value) - min) / (max - min || 1)) * 100}%`);
  };
  // A slider is repainted whenever its value can have changed: the user moved it ...
  document.addEventListener("input", (e) => e.target.matches?.("input[type=range]") && fill(e.target));
  // ... code set .value (the setter is wrapped, so no timer has to look for such changes) ...
  const value = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value");
  Object.defineProperty(HTMLInputElement.prototype, "value", {
    ...value,
    set(v) {
      value.set.call(this, v);
      if (this.type === "range") fill(this);
    },
  });
  // ... or markup did: the slider is new, or its value / min / max / step attribute changed.
  const isRange = (n) => n.nodeType === 1 && n.matches("input[type=range]");
  new MutationObserver((records) => {
    for (const m of records) {
      if (m.type === "attributes") {
        if (isRange(m.target)) fill(m.target);
        continue;
      }
      for (const n of m.addedNodes) {
        if (n.nodeType !== 1) continue;
        if (isRange(n)) fill(n);
        n.querySelectorAll("input[type=range]").forEach(fill);
      }
    }
  }).observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: "value min max step".split(" ") });
  document.querySelectorAll("input[type=range]").forEach(fill);

  return {
    invoke,
    listen,
    $,
    /** Running on Linux: a few Windows-only controls are hidden or reworded. */
    linux,
    show,
    cycleSub,
    /** Register a pane that already exists in index.html. */
    tab(paneId, opts = {}) {
      if (opts.onShow) onShow[paneId] = opts.onShow;
      if (opts.onHide) onHide[paneId] = opts.onHide;
    },
    /**
     * Create the pane `<id>-view`. Where it appears (page or sub-page) comes from MAP;
     * `title` is only used for panes MAP doesn't know. `html` fills the pane (a
     * <div class="feature-page"> wrapper is added for standard padding). Returns the pane
     * element. Use ids prefixed with your feature name to avoid clashes.
     */
    addTab({ id, title, html = "", onShow: show_, onHide: hide_ }) {
      const paneId = `${id}-view`;
      const pane = document.createElement("main");
      pane.className = "view-pane feature-pane";
      pane.id = paneId;
      pane.hidden = true;
      pane.innerHTML = `<div class="feature-page">${html}</div>`;
      document.querySelector(".toast").before(pane);
      if (show_) onShow[paneId] = show_;
      if (hide_) onHide[paneId] = hide_;
      register(paneId, title);
      return pane;
    },
  };
})();
