// Loads the 3D view (controller3d.js: three.js, the model, its renderer and textures) the first time
// the window is shown. Studio usually starts hidden in the tray (Settings > start minimised), and a
// tray start that's never opened shouldn't pay for a 3D view nobody sees. Callers of
// window.Controller3D already wait for "controller3d-ready" or check that it's there.
//
// Until then, the LED colour and brightness events (Lighting, at start) are kept here and
// controller3d.js applies them when it loads (earlyLed()).
const led = { color: null, level: null };
const keep = {
  "studio:led": (e) => { led.color = e.detail; },
  "studio:led-brightness": (e) => { led.level = e.detail; },
  "studio:led-reset": () => { led.color = null; led.level = null; led.reset = true; },
};
for (const [k, f] of Object.entries(keep)) window.addEventListener(k, f);
/** The LED state seen before the 3D view loaded: { color, level, reset }. */
export const earlyLed = () => led;

function load() { // called once
  document.removeEventListener("visibilitychange", onVisible);
  import("./controller3d.js").finally(() => { for (const [k, f] of Object.entries(keep)) window.removeEventListener(k, f); });
}
function onVisible() { if (!document.hidden) load(); }

// The Material look coloured from the 3D skin needs the skin's colour from the start (the overlay's
// theme follows the app's), so that one case loads right away.
const skinTheme = (() => { try { const p = JSON.parse(localStorage.getItem("studio.theme") || "{}"); return p.look === "material" && p.source === "skin"; } catch { return false; } })();

if (!document.hidden || skinTheme) load();
else document.addEventListener("visibilitychange", onVisible);
