// Settings > Light: the LED colour (RGB + white) and brightness, for the profile in use
// ("This profile": its own colour, as on its Profiles card) or the default that profiles
// without a colour of their own show. Brightness is shared.
(() => {
  const { invoke, $ } = Studio;
  let max = 200; // controller's per-channel limit, refreshed from get_lighting
  let picked = "#1a9fff"; // the colour as picked
  let w = 0; // 0..100 %
  let scope = "default"; // "profile" | "default"
  let lighting = null; // last get_lighting
  let profile = null; // the active profile { index, name, color }
  let inGame = false; // a game's own preset is in use (its colour is set on the Games page)

  const quote = (s) => `“${s}”`;
  const status = Studio.statusLine($("led-status"), "play-status");
  /** Run an action; a failure is shown in the status line. */
  const attempt = async (action) => {
    try {
      await action();
    } catch (e) {
      status(String(e), "err");
    }
  };

  function preview() {
    // The 3D model's light follows the picker only when that colour is the one the LED shows.
    if (!(scope === "default" && profile?.color && !inGame) && picked !== "#000000") {
      window.dispatchEvent(new CustomEvent("studio:led", { detail: picked }));
    }
    const mix = (i) => { const v = parseInt(picked.slice(i, i + 2), 16); return Math.round(v + (255 - v) * (w / 100) * 0.8); };
    const c = `rgb(${mix(1)}, ${mix(3)}, ${mix(5)})`;
    const bright = Number($("led-b").value) / 100;
    $("led-dot").style.background = c;
    $("led-dot").style.opacity = 0.25 + 0.75 * bright;
    $("led-dot").style.boxShadow = `0 0 ${20 + 50 * bright}px ${8 + 20 * bright}px ${c}`;
    $("led-color").value = picked;
    $("swatches").querySelectorAll("button").forEach((b) => b.classList.toggle("on", b.dataset.c === picked));
  }

  function reported(c) {
    // The controller's readback is coarse (0/100/200 per channel), so only show that it answered.
    $("led-reported").textContent = c
      ? "Controller connected. Colour changes apply instantly."
      : "Controller not connected. Changes will apply when it connects.";
  }

  /** The scope buttons and the line under them say which colour the LED shows and why. */
  function renderScope() {
    const name = profile ? quote(profile.name) : "this profile";
    $("led-scope").querySelectorAll("button").forEach((b) => b.classList.toggle("on", b.dataset.scope === scope));
    $("led-scope-profile").textContent = profile ? `This profile (${profile.name})` : "This profile";
    $("led-scope-profile").disabled = !profile || inGame;
    $("led-profile-clear").hidden = scope !== "profile" || !profile?.color;
    $("led-reset").hidden = scope !== "default";
    let help;
    if (inGame) help = "A game's own preset is in use; its colour is set on the Games page. This is the default for profiles without a colour of their own.";
    else if (scope === "profile") help = profile?.color
      ? `${name} shows this colour. Profiles without a colour of their own show the default.`
      : `${name} has no colour of its own yet, so it shows the default. Pick one to give it its own.`;
    else help = profile?.color
      ? `${name} has its own colour, so the light keeps showing that. This default is for profiles without one.`
      : `Shown by ${name} and every other profile without a colour of its own.`;
    $("led-scope-help").textContent = help;
  }

  /** Show a scope, with the picker on its colour (a controller colour, 0..max per channel) if it has one. */
  function useScope(next) {
    scope = next;
    const fallback = lighting?.saved.color ?? lighting?.current;
    const c = scope === "profile" ? profile?.color ?? fallback : fallback;
    if (c && (c.r || c.g || c.b || c.w)) {
      picked = Studio.ledHex(c, max);
      w = Math.round((c.w / max) * 100);
      $("led-w").value = w;
      $("led-w-val").textContent = `${w}%`;
    }
    renderScope();
    preview();
  }

  // Send at most every 80 ms while dragging, and always the final value.
  let pending = false, again = false, lastApply = 0;
  async function apply() {
    if (pending) { again = true; return; }
    pending = true;
    lastApply = Date.now();
    const color = { ...Studio.ledRgb(picked, max), w: Math.round((w / 100) * max) };
    await attempt(async () => {
      if (scope === "profile" && profile) {
        const view = await invoke("set_profile_color", { index: profile.index, color });
        profile = view.profiles[profile.index];
        status(`Saved for ${quote(profile.name)}`, "ok");
      } else {
        const now = await invoke("set_led_color", { color });
        if (lighting) lighting.saved.color = color;
        reported(now);
        status(profile?.color ? `Default saved. ${quote(profile.name)} keeps its own colour.` : "Saved", "ok");
      }
      renderScope();
    });
    setTimeout(() => {
      pending = false;
      if (again) { again = false; apply(); }
    }, 80);
  }
  const pick = (hex) => {
    picked = hex;
    preview();
    apply();
  };

  $("led-scope").addEventListener("click", (e) => {
    const b = e.target.closest("button[data-scope]");
    if (b && !b.disabled) useScope(b.dataset.scope);
  });
  $("swatches").addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (b) pick(b.dataset.c);
  });
  $("led-color").addEventListener("input", (e) => pick(e.target.value));
  $("led-w").addEventListener("input", (e) => {
    w = Number(e.target.value);
    $("led-w-val").textContent = `${w}%`;
    pick(picked);
  });

  const saveBrightness = Studio.debounced(() => attempt(async () => {
    await invoke("set_led_brightness", { brightness: Number($("led-b").value) });
    status("Saved", "ok");
  }), 120);
  $("led-b").addEventListener("input", (e) => {
    $("led-b-val").textContent = `${e.target.value}%`;
    window.dispatchEvent(new CustomEvent("studio:led-brightness", { detail: Number(e.target.value) }));
    preview();
    saveBrightness.call();
  });

  $("led-reset").addEventListener("click", () => attempt(async () => {
    await invoke("reset_lighting");
    window.dispatchEvent(new Event("studio:led-reset"));
    status("Back to the controller's own colour", "ok");
    load();
  }));

  $("led-profile-clear").addEventListener("click", () => attempt(async () => {
    if (!profile) return;
    const view = await invoke("set_profile_color", { index: profile.index, color: null });
    profile = view.profiles[profile.index];
    status(`${quote(profile.name)} now shows the default colour`, "ok");
    useScope("default");
  }));

  async function load() {
    try {
      const [s, view] = await Promise.all([invoke("get_lighting"), invoke("list_profiles").catch(() => null)]);
      lighting = s;
      max = s.channel_max;
      profile = view ? view.profiles[view.active] ?? null : null;
      inGame = !!(view?.game && !view.game.overlay);
      const b = s.saved.brightness ?? s.brightness;
      if (b != null) $("led-b").value = b;
      $("led-b-val").textContent = `${$("led-b").value}%`;
      reported(s.current);
      // Open on the colour the LED is actually showing.
      useScope(profile?.color && !inGame ? "profile" : "default");
    } catch (e) {
      status(String(e), "err");
      preview();
    }
  }

  // Another profile became active (or a colour changed on the Profiles page).
  // Not for our own saves: reloading mid-drag would fight the picker.
  Studio.listen("profile-changed", () => { if (!$("lighting-view").hidden && !pending && Date.now() - lastApply > 600) load(); });

  Studio.tab("lighting-view", { onShow: load });
})();
