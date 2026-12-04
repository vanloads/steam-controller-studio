// Focus navigation, the gamepad way: arrow keys move focus spatially between buttons (as the
// D-pad does in Steam's Big Picture), and moving through the side menu opens each page. Optionally
// the controller itself drives it: D-pad moves, A activates, B goes back to the menu, LB / RB step
// through a page's sub-pages (the tabs in the top bar, see core.js). That part is
// opt-in (Settings), because on the Controller page your presses are meant to light up the 3D model,
// not click things. While the Controller page is scoped to a game (Steam + Y in a game, or the
// Games page; remap.js) it is on whatever the setting says (`force`), LB / RB stay put so the page
// isn't left by accident, and the page may take B for itself (`onBack`). A remap prompt marked
// `.navigable` (picking a target from a list) can be navigated; other active prompts can't.
// Works in both looks; the Steam-style focus ring itself lives in steam.css.
(() => {
  const KEY = "studio.padnav";
  let padNav = false;
  let forced = false;  // on for now, without changing the saved setting
  let onBack = null;   // () => true when the page handled B
  try { padNav = localStorage.getItem(KEY) === "1"; } catch {}

  const FOCUSABLE = 'button:not(:disabled), [href], input:not([type=hidden]):not(:disabled), select:not(:disabled), textarea, summary, [tabindex]:not([tabindex="-1"])';
  const visible = (el) => {
    const r = el.getBoundingClientRect();
    return r.width > 0 && r.height > 0 && !el.closest("[hidden]") && getComputedStyle(el).visibility !== "hidden";
  };
  // Inputs that already use arrow keys for themselves.
  const ownsArrows = (el) => el.matches?.('input:not([type=checkbox]):not([type=radio]):not([type=color]), select, textarea, [contenteditable="true"]');

  /** Focus the nearest focusable in a direction ("up" | "down" | "left" | "right"). */
  function move(dir) {
    const cur = document.activeElement;
    if (!cur || cur === document.body) return focusMenu();
    // In the side menu, up/down walk the menu and open each page, like Steam's settings list.
    if (cur.classList.contains("tab") && (dir === "up" || dir === "down")) {
      const tabs = [...document.querySelectorAll(".tabs .tab")].filter(visible)
        .sort((a, b) => a.getBoundingClientRect().top - b.getBoundingClientRect().top);
      const next = tabs[tabs.indexOf(cur) + (dir === "down" ? 1 : -1)];
      if (next) { next.focus(); Studio.show(next.dataset.tab); }
      return;
    }
    const a = cur.getBoundingClientRect();
    const ax = a.left + a.width / 2, ay = a.top + a.height / 2;
    let best = null, bestScore = Infinity;
    for (const el of document.querySelectorAll(FOCUSABLE)) {
      if (el === cur || !visible(el)) continue;
      const r = el.getBoundingClientRect();
      const bx = r.left + r.width / 2, by = r.top + r.height / 2;
      const dx = bx - ax, dy = by - ay;
      const main = { up: -dy, down: dy, left: -dx, right: dx }[dir];
      if (main <= 4) continue;
      const cross = dir === "up" || dir === "down" ? Math.abs(dx) : Math.abs(dy);
      const score = main + cross * 2.5; // prefer things straight ahead
      if (score < bestScore) { bestScore = score; best = el; }
    }
    if (best) { best.focus(); best.scrollIntoView({ block: "nearest", inline: "nearest" }); }
  }

  function focusMenu() {
    (document.querySelector(".tabs .tab.active") ?? document.querySelector(".tabs .tab"))?.focus();
  }

  document.addEventListener("keydown", (e) => {
    const dir = { ArrowUp: "up", ArrowDown: "down", ArrowLeft: "left", ArrowRight: "right" }[e.key];
    if (!dir || e.altKey || e.ctrlKey || e.metaKey || ownsArrows(e.target)) return;
    // Remap's "press a key" step listens for arrows as targets.
    if (document.querySelector(".prompt.active:not(.navigable)")) return;
    e.preventDefault();
    move(dir);
  });
  // Labels used as big tiles (the audio drop zone) act like buttons.
  document.addEventListener("keydown", (e) => {
    if ((e.key === "Enter" || e.key === " ") && e.target.matches?.("label[tabindex]")) { e.preventDefault(); e.target.click(); }
  });

  // ---------- controller (opt-in) ----------
  const PAD = { DpadUp: "up", DpadDown: "down", DpadLeft: "left", DpadRight: "right" };
  let held = [];
  function onPad(state) {
    const was = held;
    held = state.buttons ?? [];
    if (!padNav && !forced) return; // the usual case: nothing more to do for a controller report
    const fresh = held.filter((b) => !was.includes(b));
    // Only while the Studio is in front, and never during a remap (presses are the input there).
    if (!fresh.length || !document.hasFocus() || document.querySelector(".prompt.active:not(.navigable)")) return;
    for (const b of fresh) {
      const cur = document.activeElement;
      if (PAD[b]) {
        // Left/right on a slider nudges it, as on the Deck.
        if (cur?.matches?.("input[type=range]") && (b === "DpadLeft" || b === "DpadRight")) {
          b === "DpadLeft" ? cur.stepDown() : cur.stepUp();
          cur.dispatchEvent(new Event("input", { bubbles: true }));
          cur.dispatchEvent(new Event("change", { bubbles: true }));
        } else move(PAD[b]);
      } else if ((b === "Lb" || b === "Rb") && !forced) {
        Studio.cycleSub(b === "Rb" ? 1 : -1);
      } else if (b === "A" && cur && cur !== document.body) {
        cur.click();
      } else if (b === "B") {
        if (onBack?.()) continue;
        document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
        focusMenu();
      }
    }
  }
  Studio.listen("controller", (e) => onPad(e.payload)).catch(() => {});

  window.FocusNav = {
    move,
    get pad() { return padNav; },
    set pad(on) { padNav = !!on; try { localStorage.setItem(KEY, on ? "1" : "0"); } catch {} },
    /** Controller navigation on for now, whatever the setting (false = back to the setting). */
    set force(on) { forced = !!on; },
    get force() { return forced; },
    /** B on the controller asks this first; it returns true when it handled B. */
    set onBack(fn) { onBack = fn; },
  };
})();
