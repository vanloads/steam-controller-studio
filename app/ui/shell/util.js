// Shared helpers for the feature pages (loaded after core.js, before the features), all added to
// window.Studio: style rules (css), text (esc), timing (debounced, poll), the toast, page pieces (statusLine,
// profileScope, launchList), settings by path, cached theme colours and LED colour conversion.
(() => {
  // A feature's own style rules, added to the page once.
  const css = (text) => document.head.append(Object.assign(document.createElement("style"), { textContent: text }));

  // HTML-escape text for innerHTML (text and attribute positions). null / undefined become "".
  const MAP = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" };
  const esc = (s) => String(s ?? "").replace(/[&<>"]/g, (c) => MAP[c]);

  // Debounced function: call(delay?) restarts the timer, cancel() drops a pending call.
  const debounced = (fn, ms = 0) => {
    let timer = null;
    return {
      call(delay = ms) {
        clearTimeout(timer);
        timer = setTimeout(fn, delay);
      },
      cancel() { clearTimeout(timer); },
    };
  };

  // The #toast box in index.html. One shared timer, so an older toast never hides a newer one early.
  let toastTimer = null;
  const toast = (msg, ms = 2600) => {
    const t = document.getElementById("toast");
    if (!t) return;
    t.textContent = msg;
    t.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => (t.hidden = true), ms);
  };

  // list_profiles for the start-up reads: the pages that load together share one call. The result
  // is only reused for one second, so later reads always ask the backend again.
  let profilesCall = null;
  const startupProfiles = () => {
    if (!profilesCall) {
      profilesCall = window.Studio.invoke("list_profiles");
      setTimeout(() => (profilesCall = null), 1000);
    }
    return profilesCall;
  };

  // Programs / websites a preset or backup would start (Rust: features/launches.rs), shown in its
  // import / restore confirmation with the "Keep program launches" switch (off by default), and a
  // warning when the file has macros (Rust: `macros`, how many).
  // `what` is "preset" or "backup"; `keep` ticks the switch; read the answer with keepLaunches(box).
  let launchCss = false;
  const launchList = (launches, what, keep = false, macros = 0) => {
    if (!launches?.length && !macros) return "";
    if (!launchCss) {
      launchCss = true;
      css(`
        .launch-warn { display: grid; gap: var(--sp-2); }
        .launch-warn p { margin: 0; }
        .launch-list { display: grid; gap: var(--sp-2); margin: 0; padding: 0; list-style: none; }
        .launch-list li { display: flex; gap: var(--sp-2); align-items: flex-start; min-width: 0; }
        .launch-list code { font: var(--fs-sm)/var(--lh-sm) ui-monospace, Consolas, monospace; overflow-wrap: anywhere; user-select: text; }
        .launch-list small, .launch-warn .switch small { display: block; color: var(--text-help); font-size: var(--fs-sm); line-height: var(--lh-sm); }`);
    }
    const typing = macros ? `<p><b>This ${esc(what)} has ${macros} macro${macros === 1 ? "" : "s"}.</b> A macro can press any keys,
      even ones that open programs. Only import it if you trust whoever made this file.</p>` : "";
    if (!launches?.length) return `<div class="launch-warn">${typing}</div>`;
    const progs = launches.some((l) => l.kind === "program");
    const sites = launches.some((l) => l.kind === "website");
    const these = progs && sites ? "programs and websites" : progs ? "programs" : "websites";
    const rows = launches.map((l) => `<li><span class="icon">${l.kind === "website" ? "language" : "terminal"}</span>
      <span><code>${esc(l.target)}</code><small>${esc(l.place)}</small></span></li>`).join("");
    return `<div class="launch-warn">
      <p><b>This ${esc(what)} opens these ${these}:</b></p>
      <ul class="launch-list">${rows}</ul>
      ${typing}
      <label class="switch"><span>Keep program launches<small>Off: those buttons and radial menu choices are left unbound.
        Only turn this on if you trust whoever made this file.${macros ? " The macros are kept either way." : ""}</small></span><input type="checkbox" data-keep-launches${keep ? " checked" : ""}></label>
    </div>`;
  };
  const keepLaunches = (box) => !!box?.querySelector("[data-keep-launches]")?.checked;

  // The "Saving to profile X" / "Saving to game · preset" line of a page whose settings are per
  // profile. onSwitch() runs when the settings in use changed (another profile or game preset): the
  // page drops a pending save and loads again. onView(view) runs for every profile view shown.
  const profileScope = (el, onSwitch, onView) => {
    let key = null; // active profile | game | preset
    const show = (v, changed) => {
      const k = `${v.active}|${v.game?.game_id ?? ""}|${v.game?.preset_id ?? ""}`;
      const switched = changed && key !== null && k !== key;
      key = k;
      const p = v.profiles?.[v.active];
      if (p) {
        const g = v.game?.overlay ? null : v.game; // a game's full preset (Games page); in-game changes save to the profile
        el.innerHTML = g ? "Saving to <b></b>" : "Saving to profile <b></b>";
        el.querySelector("b").textContent = g ? `${g.game_name} · ${g.preset_name}` : p.name;
        onView?.(v);
      }
      if (switched) onSwitch();
    };
    startupProfiles().then((v) => show(v, false)).catch(() => {});
    window.Studio.listen("profile-changed", (e) => show(e.payload, true));
  };

  // Call tick() every `ms` while `pane` is on screen: it stops by itself when the pane or the window
  // is hidden and comes back with the window. A tick still waiting for its answer is not stacked.
  // Returns start(), for the pane's onShow.
  const poll = (pane, tick, ms) => {
    let timer = null, busy = false;
    const step = async () => {
      if (pane.hidden || document.hidden) { clearInterval(timer); timer = null; return; }
      if (busy) return;
      busy = true;
      try { await tick(); } finally { busy = false; }
    };
    const start = () => { if (!timer && !pane.hidden && !document.hidden) timer = setInterval(step, ms); };
    document.addEventListener("visibilitychange", start);
    return start;
  };

  // A status line: say(text, kind) sets the text and the class "<base> <kind>" (kind: "", "ok", "err").
  const statusLine = (el, base) => (text, kind = "") => {
    el.textContent = text;
    el.className = `${base} ${kind}`;
  };

  // For live read-outs that repeat many times a second: write text (and class) only when it changed.
  const put = (el, text, cls) => {
    if (el.textContent !== text) el.textContent = text;
    if (cls !== undefined && el.className !== cls) el.className = cls;
  };

  // Settings by dotted path ("left.press_db").
  const getPath = (obj, path) => path.split(".").reduce((o, k) => o?.[k], obj);
  const setPath = (obj, path, v) => {
    const keys = path.split(".");
    const last = keys.pop();
    keys.reduce((o, k) => o[k], obj)[last] = v;
  };

  // A root custom property, for canvas drawing. Cached: only a look or colour change (studio:theme) moves them.
  const vars = new Map();
  window.addEventListener("studio:theme", () => vars.clear());
  const cssVar = (name) => {
    if (!vars.has(name)) vars.set(name, getComputedStyle(document.documentElement).getPropertyValue(name).trim());
    return vars.get(name);
  };

  // LED colours: the controller takes 0..max per channel (the backend's channel_max), pickers "#rrggbb".
  const ledHex = (c, max = 200) => "#" + [c.r, c.g, c.b].map((v) => Math.min(255, Math.round((v / max) * 255)).toString(16).padStart(2, "0")).join("");
  const ledRgb = (hex, max = 200) => {
    const ch = (i) => Math.round((parseInt(hex.slice(i, i + 2), 16) / 255) * max);
    return { r: ch(1), g: ch(3), b: ch(5) };
  };

  Object.assign(window.Studio, {
    css, esc, debounced, toast, startupProfiles, launchList, keepLaunches,
    profileScope, poll, statusLine, put, getPath, setPath, cssVar, ledHex, ledRgb,
  });
})();
