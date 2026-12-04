// Settings > General: app-wide options most people never need to change. The look and its
// colours (theme.js does the work), controller navigation (focusnav.js), start-up and tray,
// settings backup, the 3D view's quality and how its sticks move (controller3d.js) and the About text.
// Diagnostics is the other sub-page. Start-up/tray/backup: features/system.rs and backup.rs.
// Also shows the system's toasts (low battery, connection lost/back) on any page.
(() => {
  const pane = Studio.addTab({
    id: "settings",
    title: "Settings",
    html: `
      <section class="card">
        <h2>Look</h2>
        <div class="set-list" id="set-look"></div>
        <div id="set-colours" hidden>
          <p class="hint">App colours: the whole app is coloured from one seed colour, like Android's Material You.</p>
          <div class="set-list" id="set-sources"></div>
          <input type="color" id="set-custom" hidden>
        </div>
        <label class="switch"><span>Navigate with the controller<small class="set-sub">D-pad moves, A selects, B goes back to the menu,
          LB and RB switch between a page's tabs. Off while you remap a button.</small></span>
          <input type="checkbox" id="set-padnav"></label>
        <label class="switch"><span>Remap from inside a game<small class="set-sub">In a game with Game mode on, this
          brings the Studio to the front to change that game's buttons with the controller. Press it again to go back.</small></span>
          <select id="sys-ingame" aria-label="Button for remapping from inside a game">
            <option value="Y">Steam + Y</option><option value="X">Steam + X</option><option value="B">Steam + B</option>
            <option value="A">Steam + A</option><option value="">Off</option></select></label>
      </section>
      <section class="card">
        <h2>Start-up and tray</h2>
        <label class="switch"><span>Start with Windows<small class="set-sub" id="sys-auto-sub">Starts when you sign in, so your
          remaps work without opening the Studio first.</small></span><input type="checkbox" id="sys-autostart"></label>
        <label class="switch"><span>Start minimised to the tray<small class="set-sub">When it starts with Windows. Opening the
          Studio yourself always shows the window.</small></span><input type="checkbox" id="sys-minimized"></label>
        <label class="switch"><span>Closing the window keeps the Studio running in the tray<small class="set-sub">Remaps only
          work while the Studio runs. To quit, right-click the tray icon and choose Quit.</small></span>
          <input type="checkbox" id="sys-close-tray"></label>
        <label class="switch"><span>Battery and connection messages<small class="set-sub">When the controller's battery gets to
          20% and 10%, and when it disconnects or comes back.</small></span><input type="checkbox" id="sys-notices"></label>
        <p class="hint sys-msg" id="sys-status" hidden></p>
      </section>
      <section class="card">
        <h2>Emulators</h2>
        <label class="switch"><span>Trackpads and motion for emulators<small class="set-sub">For emulators that read them
          from a "DSU" or "cemuhook" server, such as Eden, Dolphin and Azahar (Eden gets the trackpads only this way).
          While the virtual controller is plugged in, the Studio answers on this PC only (127.0.0.1, port 26760).
          Off by default. In the emulator, add the server 127.0.0.1:26760.</small></span>
          <input type="checkbox" id="emu-server"></label>
        <p class="hint sys-msg" id="emu-status" hidden></p>
      </section>
      <section class="card">
        <h2>Backup</h2>
        <p class="hint">One file with all your settings: profiles, remaps, sticks, trackpads, gyro, haptics, light and the 3D
          look. Saved in <span id="sys-backups-dir">Documents\\Steam Controller Studio\\Backups</span>. Not included: the games library and game
          presets, saved sounds, app colours and the stick motion below. A backup can contain macros that type anything, so
          only restore files you trust.</p>
        <div class="sys-row">
          <button id="sys-backup"><span class="icon">backup</span>Back up settings</button>
          <button class="ghost" id="sys-restore"><span class="icon">settings_backup_restore</span>Restore from backup</button>
          <input type="file" accept=".json,application/json" id="sys-file" hidden>
        </div>
        <div class="sys-confirm" id="sys-confirm" hidden></div>
        <p class="hint sys-msg" id="sys-backup-status" hidden></p>
      </section>
      <section class="card">
        <h2>Trackpad mist</h2>
        <p class="hint">The colour of the dust your thumb pushes around the trackpads in the 3D view.</p>
        <div class="mist-row">
          <input type="color" id="set-mist" aria-label="Mist colour">
          <div class="mist-swatches" id="set-mist-presets">
            <button data-mist="#f3f6ff" title="White">White</button>
            <button data-mist="#66c0f4" title="Steam blue">Blue</button>
            <button data-mist="#e8c79a" title="Sand">Sand</button>
            <button data-mist="#ff5fb0" title="Pink">Pink</button>
            <button data-mist="#8fff9c" title="Green">Green</button>
          </div>
        </div>
        <style>
          #settings-view .mist-row { display: flex; flex-wrap: wrap; gap: var(--sp-3); align-items: center; }
          #settings-view #set-mist { width: var(--ctl-h); height: var(--ctl-h); padding: 0; border: none; background: none; cursor: pointer; }
          #settings-view .mist-swatches { display: flex; flex-wrap: wrap; gap: var(--sp-2); }
          #settings-view .mist-swatches button { padding: 0 var(--sp-3) 0 var(--sp-2); gap: var(--sp-2); }
          #settings-view .mist-swatches button::before { content: ""; width: 14px; height: 14px; border-radius: 50%; background: var(--c); box-shadow: inset 0 0 0 1px #0004; }
          #settings-view .mist-swatches button.on { outline: 2px solid var(--md-primary); outline-offset: 1px; }
        </style>
      </section>
      <section class="card">
        <h2>3D quality</h2>
        <p class="hint">How the 3D controller is drawn. Lower it if the view stutters on a laptop. Without a choice here
        it starts at High and steps down by itself when the view runs under 40 frames a second.</p>
        <div class="set-list" id="set-quality"></div>
      </section>
      <section class="card">
        <h2>Stick motion in the 3D view</h2>
        <p class="hint">Only changes how the sticks on the 3D controller move, not what games get (that's under <b>Sticks</b>).
        Measured uses the pivot point and tilt worked out from Valve's own 3D files, so it moves like the real stick.</p>
        <div class="set-list" id="set-feels"></div>
      </section>
      <section class="card set-about">
        <h2>About</h2>
        <p class="hint"><b>This is an experiment in active development, not a finished product.</b> It is an open-source project started by
        one person, and nobody makes money from it. Bugs are fixed as fast as possible, but there is no support team and no promised time.
        Please report problems on GitHub: github.com/vanloads/steam-controller-studio/issues</p>
        <p class="hint">Steam Controller Studio is an unofficial, open-source tool made by fans. It is not affiliated with,
        endorsed or sponsored by Valve Corporation. Steam, Steam Deck and Steam Controller are trademarks of Valve.
        The SteamOS look is a homage drawn from scratch: no Valve fonts or UI artwork are included. The 3D model and button
        legends (including the logo on the Steam button) are adapted from Valve's published CAD under CC BY-NC-SA 4.0, so this app stays free and non-commercial.</p>
        <div class="sys-row"><button class="ghost" id="set-licenses"><span class="icon">description</span>Licenses and credits</button></div>
        <pre class="set-licenses-text" id="set-licenses-text" hidden></pre>
      </section>`,
    onShow: () => { loadSystem(); loadEmu(); render(); },
  });

  Studio.css(`
    .set-list { display: grid; gap: var(--sp-1); }
    .set-opt { display: flex; gap: var(--sp-3); align-items: center; justify-content: flex-start; text-align: left; white-space: normal; min-width: 0;
      height: auto; min-height: 64px; padding: var(--sp-2) var(--sp-4); border-radius: var(--r-card);
      background: var(--md-surface-container-high); color: var(--md-on-surface); }
    .set-opt .grow { display: grid; flex: 1; gap: 2px; min-width: 0; }
    .set-opt small { color: var(--md-on-surface-variant); font-weight: 400; font-size: var(--fs-sm); line-height: var(--lh-sm); }
    .set-opt.on { background: var(--md-secondary-container); color: var(--md-on-secondary-container); }
    .set-opt.on small { color: inherit; opacity: 0.8; }
    .set-opt .seed { width: var(--ctl-h-sm); height: var(--ctl-h-sm); border-radius: 50%; flex: none; box-shadow: 0 0 0 1px var(--md-outline-variant); }
    #set-colours { display: grid; gap: var(--sp-2); }
    #set-colours[hidden] { display: none; }
    .sys-msg { margin: 0; overflow-wrap: anywhere; }
    .set-licenses-text { max-height: 50vh; overflow: auto; margin: var(--sp-3) 0 0; padding: var(--sp-3) var(--sp-4); border-radius: var(--r-card);
      background: var(--md-surface-container-high); color: var(--md-on-surface); font: var(--fs-sm)/var(--lh-sm) ui-monospace, Consolas, monospace; white-space: pre-wrap; overflow-wrap: anywhere; user-select: text; }
    .set-licenses-text[hidden] { display: none; }
    .sys-confirm { display: grid; gap: var(--sp-3); padding: var(--sp-3) var(--sp-4); border-radius: var(--r-card);
      background: var(--tag-bg); overflow-wrap: anywhere; }
    .sys-confirm[hidden] { display: none; }
    .sys-confirm p { margin: 0; }
    #settings-view label.switch:has(input:disabled) { opacity: 0.55; }
    .switch .set-sub, .switch small { display: block; color: var(--text-help); font-weight: 400; font-size: var(--fs-sm); line-height: var(--lh-sm); }`);

  const q = (sel) => pane.querySelector(sel);
  if (Studio.linux) {
    // Linux: an autostart entry for your desktop instead of Windows' start-up list.
    q("#sys-autostart").previousElementSibling.firstChild.nodeValue = "Start when you sign in";
    q("#sys-minimized").previousElementSibling.querySelector("small").textContent = "When it starts at sign-in. Opening the Studio yourself always shows the window.";
  }
  // Licenses and credits: shows legal/THIRD_PARTY_NOTICES.md (bundled with the UI) as plain text.
  q("#set-licenses").addEventListener("click", async () => {
    const box = q("#set-licenses-text");
    if (!box.hidden) { box.hidden = true; return; }
    if (!box.textContent) {
      try { box.textContent = await (await fetch("legal/THIRD_PARTY_NOTICES.md")).text(); }
      catch (err) { box.textContent = `Couldn't load the notices (${err}). They are in THIRD_PARTY_NOTICES.md next to the app and on GitHub.`; }
    }
    box.hidden = false;
  });
  // One row of a choice list: a radio mark (or `icon`), a title with a line of help under it (`sub`, false for none),
  // then `tail`. `attrs` carries the data attribute the click handler reads (and "disabled").
  const opt = (attrs, on, title, sub, icon = on ? "radio_button_checked" : "radio_button_unchecked", tail = "") =>
    `<button class="set-opt ${on ? "on" : ""}" ${attrs}><span class="icon">${icon}</span>
      <span class="grow">${title}${sub === false ? "" : `<small>${sub}</small>`}</span>${tail}</button>`;
  const LOOKS = [
    ["steam", "SteamOS", "Dark blue-grey with Steam blue, big rows made for the controller. The default."],
    ["material", "Material", "Android-style Material You. Colours can follow the controller light or the 3D skin."],
  ];

  function renderLook() {
    const T = window.StudioTheme;
    const look = T?.look ?? document.documentElement.dataset.look;
    q("#set-look").innerHTML = LOOKS.map(([id, name, sub]) => opt(`data-look-opt="${id}"`, id === look, name, sub)).join("");
    q("#set-colours").hidden = look !== "material" || !T;
    if (T && look === "material") {
      q("#set-sources").innerHTML = T.sources.map((s) => {
        const off = !s.hex;
        const why = s.id === "led" ? "Set a light colour under Settings > Light first" : "Open the Controller page to load the 3D view";
        return opt(`data-src="${s.id}" ${off ? "disabled" : ""}`, s.on, s.label, off && why, s.icon,
          `<span class="seed" style="background:${s.hex ?? "transparent"}"></span>`);
      }).join("");
      q("#set-custom").value = T.sources.find((s) => s.id === "custom").hex;
    }
    q("#set-padnav").checked = !!window.FocusNav?.pad;
  }
  const repaint = () => { if (!pane.hidden) renderLook(); };
  window.addEventListener("studio:theme", repaint);
  window.addEventListener("studio:theme-seeds", repaint);
  q("#set-padnav").addEventListener("change", (e) => { if (window.FocusNav) window.FocusNav.pad = e.target.checked; });
  q("#set-custom").addEventListener("input", (e) => window.StudioTheme?.setSource("custom", e.target.value));

  const QUALITY_TEXT = {
    high: "Studio lighting with glow round the status light and neon, soft shadows and ambient occlusion.",
    balanced: "Glow and soft shadow, no ambient occlusion, a little less sharp on high-DPI screens.",
    low: "No glow or shadows. For older laptops.",
  };
  function renderQuality() {
    const info = window.Controller3D?.quality;
    if (!info) return;
    const auto = !info.chosen;
    q("#set-quality").innerHTML = opt('data-quality=""', auto, `Automatic${auto ? ` (now ${info.levels.find((l) => l.id === info.level)?.name ?? info.level})` : ""}`,
        info.lowered ? "Lowered because the view was running slowly. Pick High to go back." : "High, lowered by itself if the view runs slowly.")
      + info.levels.map((l) => opt(`data-quality="${l.id}" ${!info.supported && l.id !== "low" ? "disabled" : ""}`,
        info.chosen === l.id, l.name, QUALITY_TEXT[l.id] ?? "")).join("");
  }
  window.addEventListener("studio:quality3d", () => { if (!pane.hidden) renderQuality(); });

  async function render() {
    renderLook();
    const c3d = window.Controller3D;
    if (!c3d) return;
    renderQuality();
    const feels = await c3d.stickFeels();
    // Measured (the real geometry) first; the rest are older experiments.
    feels.sort((a, b) => (b.id === "measured") - (a.id === "measured"));
    q("#set-feels").innerHTML = feels.map((m) =>
      opt(`data-feel="${m.id}"`, m.id === c3d.stickFeel, `${m.name}${m.id === "measured" ? " (built in)" : ""}`, m.summary)).join("");
  }

  pane.addEventListener("click", async (e) => {
    const l = e.target.closest("[data-look-opt]");
    if (l) { window.StudioTheme?.setLook(l.dataset.lookOpt); return; }
    const s = e.target.closest("[data-src]");
    if (s) {
      if (s.dataset.src === "custom") q("#set-custom").click();
      window.StudioTheme?.setSource(s.dataset.src);
      return;
    }
    const qb = e.target.closest("[data-quality]");
    if (qb && window.Controller3D?.setQuality) { window.Controller3D.setQuality(qb.dataset.quality || null); renderQuality(); return; }
    const b = e.target.closest("[data-feel]");
    if (!b || !window.Controller3D) return;
    await window.Controller3D.setStickFeel(b.dataset.feel);
    render();
  });
  window.addEventListener("studio:stick-feel", () => { if (!pane.hidden) render(); });

  // ---------------------------------------------------------------- start-up and tray

  let sys = null;
  const say = (id, text, err = false) => {
    const el = q(id);
    el.textContent = text ?? "";
    el.hidden = !text;
    el.classList.toggle("err", err);
  };

  function renderSystem() {
    if (!sys) return;
    q("#sys-autostart").checked = sys.autostart;
    q("#sys-minimized").checked = sys.start_minimized;
    q("#sys-minimized").disabled = !sys.autostart;
    q("#sys-close-tray").checked = sys.close_to_tray;
    q("#sys-notices").checked = sys.notices;
    q("#sys-ingame").value = sys.in_game_button ?? "";
    q("#sys-auto-sub").textContent = sys.autostart_elsewhere
      ? `${Studio.linux ? "Your desktop" : "Windows"} currently starts another copy (${sys.autostart_elsewhere}). Turn this on to start this one instead.`
      : "Starts when you sign in, so your remaps work without opening the Studio first.";
    if (sys.backups_dir) q("#sys-backups-dir").textContent = sys.backups_dir;
  }

  async function loadSystem() {
    try {
      sys = await Studio.invoke("get_system_settings");
      renderSystem();
    } catch (e) {
      say("#sys-status", `Couldn't read these settings: ${e}`, true);
    }
  }

  q("#sys-autostart").addEventListener("change", async (e) => {
    try {
      sys = await Studio.invoke("set_autostart", { enabled: e.target.checked });
      say("#sys-status", "");
    } catch (err) {
      say("#sys-status", `Couldn't change the start-up entry: ${err}`, true);
    }
    renderSystem();
  });
  for (const [id, key] of [["#sys-minimized", "start_minimized"], ["#sys-close-tray", "close_to_tray"], ["#sys-notices", "notices"]]) {
    q(id).addEventListener("change", async (e) => {
      if (!sys) return;
      const settings = { start_minimized: sys.start_minimized, close_to_tray: sys.close_to_tray, notices: sys.notices,
        in_game_button: sys.in_game_button ?? null, [key]: e.target.checked };
      try {
        sys = await Studio.invoke("set_system_settings", { settings });
      } catch (err) {
        say("#sys-status", `Couldn't save that: ${err}`, true);
      }
      renderSystem();
    });
  }

  q("#sys-ingame").addEventListener("change", async (e) => {
    if (!sys) return;
    const settings = { start_minimized: sys.start_minimized, close_to_tray: sys.close_to_tray, notices: sys.notices, in_game_button: e.target.value || null };
    try {
      sys = await Studio.invoke("set_system_settings", { settings });
    } catch (err) {
      say("#sys-status", `Couldn't save that: ${err}`, true);
    }
    renderSystem();
  });

  // ---------------------------------------------------------------- emulator server (opt-in)

  function renderEmu(s) {
    q("#emu-server").checked = s.enabled;
    say("#emu-status", s.error ?? (s.enabled
      ? (s.running ? (s.clients ? `On: ${s.clients} emulator${s.clients > 1 ? "s" : ""} connected.` : "On: waiting for an emulator on 127.0.0.1:26760.") : "Starts when the virtual controller is plugged in.")
      : ""), !!s.error);
  }

  async function loadEmu() {
    try {
      renderEmu(await Studio.invoke("get_emulator_server"));
    } catch (e) {
      say("#emu-status", `Couldn't read this setting: ${e}`, true);
    }
  }

  q("#emu-server").addEventListener("change", async (e) => {
    try {
      renderEmu(await Studio.invoke("set_emulator_server", { enabled: e.target.checked }));
      setTimeout(loadEmu, 1000); // the server opens with the next controller report
    } catch (err) {
      say("#emu-status", `Couldn't save that: ${err}`, true);
    }
  });

  // ---------------------------------------------------------------- backup and restore

  const MAX_BACKUP = 64 * 1024 * 1024;
  let pending = null; // text of the backup picked for restoring
  const { esc } = Studio;

  const when = (iso) => {
    const d = new Date(iso);
    return isNaN(d) ? "an unknown date" : d.toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
  };

  q("#sys-backup").addEventListener("click", async (e) => {
    const b = e.currentTarget;
    b.disabled = true;
    try {
      const path = await Studio.invoke("backup_settings");
      say("#sys-backup-status", `Saved ${path}`);
    } catch (err) {
      say("#sys-backup-status", `Backup failed: ${err}`, true);
    } finally {
      b.disabled = false;
    }
  });

  q("#sys-restore").addEventListener("click", () => q("#sys-file").click());
  q("#sys-file").addEventListener("change", async (e) => {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file) return;
    say("#sys-backup-status", "");
    if (file.size > MAX_BACKUP) return say("#sys-backup-status", "That file is too large to be a backup.", true);
    try {
      const text = await file.text();
      const info = await Studio.invoke("inspect_backup", { text });
      pending = text;
      showConfirm(file.name, info);
    } catch (err) {
      q("#sys-confirm").hidden = true;
      say("#sys-backup-status", `Can't restore that file: ${err}`, true);
    }
  });

  function showConfirm(name, info) {
    const n = info.files.length;
    const box = q("#sys-confirm");
    box.innerHTML = `<p><b>Restore ${esc(name)}?</b></p>
      <p class="hint">Made ${esc(when(info.created))}${info.app_version ? ` with version ${esc(info.app_version)}` : ""}, ${n}
      settings file${n === 1 ? "" : "s"}. Your current settings are saved as a backup first, then replaced.</p>
      ${Studio.launchList(info.launches, "backup", false, info.macros)}
      <div class="sys-row"><button data-sys="do-restore"><span class="icon">settings_backup_restore</span>Restore</button>
      <button class="ghost" data-sys="cancel">Cancel</button></div>`;
    box.hidden = false;
  }

  q("#sys-confirm").addEventListener("click", async (e) => {
    const act = e.target.closest("[data-sys]")?.dataset.sys;
    const box = q("#sys-confirm");
    if (act === "cancel") {
      pending = null;
      box.hidden = true;
    } else if (act === "do-restore" && pending) {
      box.querySelectorAll("button").forEach((b) => (b.disabled = true));
      try {
        const r = await Studio.invoke("restore_settings_backup", { text: pending, keepLaunches: Studio.keepLaunches(box) });
        pending = null;
        box.innerHTML = `<p><b>Restored ${r.written} file${r.written === 1 ? "" : "s"}.</b> Restart the Studio to use them.</p>
          <p class="hint">Your settings from before are saved in ${esc(r.safety_backup)}</p>
          <div class="sys-row"><button data-sys="restart"><span class="icon">restart_alt</span>Restart now</button></div>`;
      } catch (err) {
        box.hidden = true;
        say("#sys-backup-status", `Restore failed: ${err}`, true);
      }
    } else if (act === "restart") {
      Studio.invoke("restart_studio").catch((err) => say("#sys-backup-status", `Couldn't restart: ${err}`, true));
    }
  });

  // ---------------------------------------------------------------- messages from the system

  // Same toast as the other pages (index.html #toast); battery and connection news stays longer.
  Studio.listen("system-notice", (e) => Studio.toast(e.payload.text, 6000)).catch(() => {});
  // The tray's "Pause remaps" flips the Controller page's "Send remaps to Windows" switch.
  Studio.listen("pc-output-changed", (e) => {
    const box = document.getElementById("pc-output");
    if (box) box.checked = !!e.payload;
  }).catch(() => {});

  // ---------------------------------------------------------------- trackpad mist colour
  // Saved in localStorage, applied live by controller3d.js ("studio:mist").

  const mist = q("#set-mist");
  const paintMist = () => {
    let c = "#f3f6ff";
    try { c = (localStorage.getItem("studio.mistColor") || c).toLowerCase(); } catch {}
    mist.value = c;
    pane.querySelectorAll("[data-mist]").forEach((b) => { b.style.setProperty("--c", b.dataset.mist); b.classList.toggle("on", b.dataset.mist === c); });
  };
  const setMist = (c) => { try { localStorage.setItem("studio.mistColor", c); } catch {} paintMist(); window.dispatchEvent(new Event("studio:mist")); };
  mist.addEventListener("input", () => setMist(mist.value));
  q("#set-mist-presets").addEventListener("click", (e) => { const b = e.target.closest("[data-mist]"); if (b) setMist(b.dataset.mist); });
  paintMist();
})();
