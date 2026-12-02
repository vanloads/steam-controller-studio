// On-screen overlay window: draws the profile toast and the radial menu. All decisions are made
// in Rust (app/src-tauri/src/features/overlay.rs); this file only listens and animates.
// It calls no commands. Events: "overlay-toast" {kind: "profile" | "on" | "off" | "error", text, detail, ms, color},
// "overlay-radial" {open, selected, slices, fired, animation: "fast" | "off" | "smooth", seq},
// answered with "overlay-radial-shown" {seq} once an opened menu is painted (latency hook),
// "overlay-theme" {vars} (the main window's dynamic colours, see ui/features/radial.js).
(() => {
  const { listen, emit } = window.__TAURI__.event;
  const $ = (id) => document.getElementById(id);
  const THEME_KEY = "studio.overlay.vars";
  const TOAST_MS = 1500;
  // A slice icon the subset icon font doesn't have (typed into overlay.json by hand) would show as
  // its name in letters: show a "help" icon instead (ICON_NAMES: vendor/fonts/material-symbols-rounded.names.js).
  const icon = (n) => (!window.ICON_NAMES || window.ICON_NAMES.has(n) ? n : "help");

  // ---------- theme ----------
  function applyTheme(vars) {
    if (!vars || typeof vars !== "object") return;
    const root = document.documentElement.style;
    for (const [k, v] of Object.entries(vars)) if (k.startsWith("--md-")) root.setProperty(k, v);
  }
  try { applyTheme(JSON.parse(localStorage.getItem(THEME_KEY) || "null")); } catch {}
  // What must be in place before "overlay-ready" goes out, so the Studio can send what it queued
  // while this window was being created (first toast / radial open): every listener, and the
  // pill's logo. The logo goes into the page itself so its outline follows the text colour.
  const listening = [
    listen("overlay-theme", (e) => applyTheme(e.payload?.vars)),
    fetch("../brand/logo-mark.svg").then((r) => r.text()).then((svg) => {
      $("ov-logo").outerHTML = svg.replace("<svg", `<svg class="ov-logo" aria-hidden="true"`);
    }),
  ];
  window.addEventListener("storage", (e) => {
    if (e.key === THEME_KEY) try { applyTheme(JSON.parse(e.newValue || "null")); } catch {}
  });

  // ---------- toast (pill) ----------
  const toast = $("ov-toast");
  const queue = [];
  let toastTimer = 0;
  let showing = false;

  function show(t) {
    showing = true;
    toast.dataset.kind = t.kind || "profile";
    $("ov-toast-main").textContent = t.text || "";
    $("ov-toast-detail").textContent = t.detail || "";
    toast.title = [t.text, t.detail].filter(Boolean).join(" · ");
    const dot = $("ov-dot");
    dot.classList.toggle("has", t.kind === "profile" && !!t.color);
    dot.style.background = t.kind === "profile" && t.color ? t.color : "";
    clearTimeout(toastTimer);
    toast.hidden = false;
    toast.classList.remove("in", "out");
    void toast.offsetWidth; // restart the animation
    toast.classList.add("in");
    const ms = Number(t.ms) || (t.kind === "error" ? 3000 : 1800);
    toastTimer = setTimeout(() => {
      toast.classList.replace("in", "out");
      toastTimer = setTimeout(() => {
        toast.hidden = true;
        toast.classList.remove("out");
        showing = false;
        if (queue.length) show(queue.shift());
      }, 230);
    }, ms);
  }

  // A new profile toast replaces the one on screen; anything else waits its turn (at most 3).
  function showToast(t) {
    if (!showing || (t.kind === "profile" && toast.dataset.kind === "profile")) return show(t);
    if (queue.length < 3) queue.push(t);
  }
  listening.push(listen("overlay-toast", (e) => showToast(e.payload)));

  // ---------- radial menu ----------
  const radial = $("ov-radial");
  const R_IN = 78, R_OUT = 210, GAP = 3; // SVG units (viewBox -220..220)
  let slices = [];
  let selected = null;
  let closeTimer = 0;

  const rad = (deg) => (deg * Math.PI) / 180;
  // Bearing 0 = up, clockwise; SVG y grows downwards.
  const pt = (r, deg) => [r * Math.sin(rad(deg)), -r * Math.cos(rad(deg))];

  function wedge(i, n) {
    if (n === 1) {
      return `M0 ${-R_OUT}A${R_OUT} ${R_OUT} 0 1 1 0 ${R_OUT}A${R_OUT} ${R_OUT} 0 1 1 0 ${-R_OUT}Z` +
        `M0 ${-R_IN}A${R_IN} ${R_IN} 0 1 0 0 ${R_IN}A${R_IN} ${R_IN} 0 1 0 0 ${-R_IN}Z`;
    }
    const w = 360 / n, a0 = i * w - w / 2, a1 = i * w + w / 2;
    // Constant-width gaps: trim each edge by an angle that depends on the radius.
    const g = (r) => (Math.asin(Math.min(1, GAP / r)) * 180) / Math.PI;
    const [x0, y0] = pt(R_OUT, a0 + g(R_OUT)), [x1, y1] = pt(R_OUT, a1 - g(R_OUT));
    const [x2, y2] = pt(R_IN, a1 - g(R_IN)), [x3, y3] = pt(R_IN, a0 + g(R_IN));
    const large = w > 180 ? 1 : 0;
    return `M${x0} ${y0}A${R_OUT} ${R_OUT} 0 ${large} 1 ${x1} ${y1}L${x2} ${y2}A${R_IN} ${R_IN} 0 ${large} 0 ${x3} ${y3}Z`;
  }

  const esc = (s) => String(s ?? "").replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

  function build() {
    const n = slices.length;
    $("ov-wheel").innerHTML =
      `<circle class="ov-ring" r="${R_OUT + 6}"/>` +
      slices.map((_, i) => `<path class="ov-slice" data-i="${i}" d="${wedge(i, n)}"/>`).join("");
    const mid = (R_IN + R_OUT) / 2 / 440; // fraction of the wheel's size
    $("ov-items").innerHTML = slices
      .map((s, i) => {
        const [x, y] = n === 1 ? [0, -mid] : pt(mid, (360 / n) * i);
        return `<div class="ov-item" data-i="${i}" style="translate: calc(var(--size) * ${x}) calc(var(--size) * ${y})">
          ${s.icon ? `<span class="icon">${esc(icon(s.icon))}</span>` : ""}
          <span class="ov-item-label">${esc(s.label || `Slice ${i + 1}`)}</span></div>`;
      })
      .join("");
  }

  function highlight() {
    radial.querySelectorAll("[data-i]").forEach((el) => el.classList.toggle("on", Number(el.dataset.i) === selected));
    const s = selected == null ? null : slices[selected];
    $("ov-hub-icon").textContent = s?.icon ? icon(s.icon) : (s ? "radio_button_checked" : "radio_button_unchecked");
    $("ov-hub-label").textContent = s ? s.label || `Slice ${selected + 1}` : "";
    $("ov-hub").classList.toggle("picked", s != null);
  }

  function openRadial(list, anim) {
    clearTimeout(closeTimer);
    radial.dataset.anim = anim || "fast";
    if (Array.isArray(list)) slices = list;
    selected = null;
    build();
    highlight();
    radial.hidden = false;
    radial.classList.remove("in", "out", "fired");
    void radial.offsetWidth;
    radial.classList.add("in");
  }

  function closeRadial(fired) {
    if (radial.hidden) return;
    radial.classList.remove("in");
    radial.classList.toggle("fired", fired != null);
    radial.classList.add("out");
    const ms = radial.dataset.anim === "off" ? 0 : 400;
    closeTimer = setTimeout(() => { radial.hidden = true; radial.classList.remove("out", "fired"); }, ms);
  }

  listening.push(listen("overlay-radial", (e) => {
    const p = e.payload || {};
    if (p.open) {
      if (p.slices || radial.hidden) openRadial(p.slices, p.animation);
      selected = p.selected ?? null;
      highlight();
      // Two frames later the opened menu has been painted: tell the Studio (open latency).
      if (p.seq != null) requestAnimationFrame(() => requestAnimationFrame(() => emit("overlay-radial-shown", { seq: p.seq }).catch(() => {})));
    } else {
      if (p.fired != null) { selected = p.fired; highlight(); }
      closeRadial(p.fired);
    }
  }));

  Promise.allSettled(listening).then(() => emit("overlay-ready").catch(() => {}));
})();
