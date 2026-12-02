// App look. Two looks share the same --md-* colour roles, so feature pages never need to know
// which one is on:
//  - "steam" (default): a fixed blue-grey palette in the spirit of SteamOS / Big Picture, plus
//    steam.css (scoped by <html data-look="steam">). An unofficial homage.
//  - "material": dynamic colour, the Android "Material You" way. The scheme is generated from one
//    seed colour with Google's material-color-utilities (vendor/mcu, Apache 2.0). The seed can be
//    the Studio's own purple, the controller's LED colour, the 3D skin, or any colour you pick.
//
// Emits "studio:theme" on window after every change (the 3D view repaints its highlights).
// Listens for "studio:led" and "studio:skin" (detail = "#rrggbb") from Lighting and the 3D view.
import { Hct, SchemeTonalSpot, MaterialDynamicColors as C, Blend, argbFromHex, hexFromArgb } from "../vendor/mcu/index.js";

const STUDIO_PURPLE = "#6750a4";
const KEY = "studio.theme";
const ROLES = {
  primary: C.primary, "on-primary": C.onPrimary, "primary-container": C.primaryContainer, "on-primary-container": C.onPrimaryContainer,
  secondary: C.secondary, "on-secondary": C.onSecondary, "secondary-container": C.secondaryContainer, "on-secondary-container": C.onSecondaryContainer,
  tertiary: C.tertiary, "on-tertiary": C.onTertiary, "tertiary-container": C.tertiaryContainer, "on-tertiary-container": C.onTertiaryContainer,
  error: C.error, "on-error": C.onError, "error-container": C.errorContainer,
  surface: C.surface, "surface-dim": C.surfaceDim, "surface-bright": C.surfaceBright,
  "surface-container-lowest": C.surfaceContainerLowest, "surface-container-low": C.surfaceContainerLow,
  "surface-container": C.surfaceContainer, "surface-container-high": C.surfaceContainerHigh,
  "surface-container-highest": C.surfaceContainerHighest,
  "on-surface": C.onSurface, "on-surface-variant": C.onSurfaceVariant, outline: C.outline, "outline-variant": C.outlineVariant,
  "inverse-surface": C.inverseSurface, "inverse-on-surface": C.inverseOnSurface, "inverse-primary": C.inversePrimary,
};

// SteamOS-style palette mapped onto the M3 roles. Fixed on purpose: Steam's look is one dark
// blue-grey scheme with a single blue accent, not a generated one. Tertiary is what a pressed
// button glows in the 3D view, primary is "selected", success is "acts as".
const STEAM = {
  primary: "#1a9fff", "on-primary": "#ffffff", "primary-container": "#173b5c", "on-primary-container": "#d4ebff",
  secondary: "#b8c6d4", "on-secondary": "#0e141b", "secondary-container": "#3d4450", "on-secondary-container": "#ffffff",
  tertiary: "#66c0f4", "on-tertiary": "#06263a", "tertiary-container": "#1b3a52", "on-tertiary-container": "#cfe9fb",
  error: "#ff6b62", "on-error": "#ffffff", "error-container": "#4a1f22",
  surface: "#171a21", "surface-dim": "#0e1014", "surface-bright": "#3d4450",
  "surface-container-lowest": "#0b0d11", "surface-container-low": "#1b1f27",
  "surface-container": "#23262e", "surface-container-high": "#2c313b",
  "surface-container-highest": "#363c47",
  "on-surface": "#e8ebee", "on-surface-variant": "#8b929a", outline: "#4b525e", "outline-variant": "#30353e",
  "inverse-surface": "#dcdedf", "inverse-on-surface": "#171a21", "inverse-primary": "#0e6fc7",
  success: "#5ec34a",
};

let pref = { look: "steam", source: "studio", custom: STUDIO_PURPLE };
try { pref = { ...pref, ...JSON.parse(localStorage.getItem(KEY) || "{}") }; } catch {}
const seeds = { studio: STUDIO_PURPLE, led: null, skin: null };
const dark = matchMedia("(prefers-color-scheme: dark)");
let current = null;

function seed() {
  if (pref.source === "custom") return pref.custom;
  return seeds[pref.source] ?? STUDIO_PURPLE;
}

function compute(seedHex, isDark) {
  const src = Hct.fromInt(argbFromHex(seedHex));
  const scheme = new SchemeTonalSpot(src, isDark, 0);
  const vars = {};
  for (const [name, role] of Object.entries(ROLES)) vars[`--md-${name}`] = hexFromArgb(role.getArgb(scheme));
  // "Success" green, harmonised toward the seed so it belongs to the palette.
  const g = Hct.fromInt(Blend.harmonize(argbFromHex("#2e9e57"), src.toInt()));
  vars["--md-success"] = hexFromArgb(Hct.from(g.hue, Math.max(g.chroma, 40), isDark ? 80 : 40).toInt());
  return vars;
}

function apply(animate = false) {
  const steam = pref.look === "steam";
  const s = steam ? STEAM.primary : seed();
  const key = `${pref.look}|${s}|${dark.matches}`;
  if (key === current) return;
  current = key;
  // Steam's UI is dark-only, whatever the Windows app theme says.
  const vars = steam ? Object.fromEntries(Object.entries(STEAM).map(([k, v]) => [`--md-${k}`, v])) : compute(s, dark.matches);
  const commit = () => {
    const el = document.documentElement;
    el.dataset.look = pref.look;
    for (const [k, v] of Object.entries(vars)) el.style.setProperty(k, v);
    window.dispatchEvent(new CustomEvent("studio:theme", { detail: { seed: s, look: pref.look } }));
    announce();
  };
  const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
  if (animate && document.startViewTransition && !calm) {
    document.documentElement.classList.add("theme-switch");
    const t = document.startViewTransition(commit);
    t.ready.catch(() => {}); // skipped by a newer switch: nothing to report
    t.finished.finally(() => document.documentElement.classList.remove("theme-switch"));
  } else commit();
}

function save() { try { localStorage.setItem(KEY, JSON.stringify(pref)); } catch {} }

// ---------- seeds coming from the rest of the app ----------
window.addEventListener("studio:led", (e) => { seeds.led = e.detail; if (pref.source === "led") apply(true); announce(); });
window.addEventListener("studio:skin", (e) => { seeds.skin = e.detail; if (pref.source === "skin") apply(true); announce(); });
dark.addEventListener("change", () => apply(true));

// The LED colour is known before the Lighting page is ever opened.
(async () => {
  try {
    const s = await window.__TAURI__.core.invoke("get_lighting");
    const c = s.saved?.color ?? s.current;
    if (c && (c.r || c.g || c.b)) {
      seeds.led = window.Studio.ledHex(c, s.channel_max || 200);
      if (pref.source === "led") apply(true);
    }
  } catch {}
  announce();
})();

// ---------- choices (shown by Settings > General > Look) ----------
const SOURCES = [
  ["studio", "Studio purple", "auto_awesome"],
  ["led", "Match the controller light", "lightbulb"],
  ["skin", "Match the 3D skin", "palette"],
  ["custom", "Pick a colour", "colorize"],
];
// Settings repaints its list when a seed arrives (studio:theme only fires when colours change).
function announce() { window.dispatchEvent(new Event("studio:theme-seeds")); }
function setLook(look) {
  if (look !== "steam" && look !== "material") return;
  pref.look = look;
  save();
  apply(true);
}
function setSource(source, custom) {
  if (!SOURCES.some(([id]) => id === source)) return;
  pref.source = source;
  if (source === "custom" && custom) pref.custom = custom;
  save();
  apply(true);
}

apply(false);

window.StudioTheme = {
  apply, setLook, setSource,
  get look() { return pref.look; },
  get seed() { return seed(); },
  /** App colour choices for the Material look: [{ id, label, icon, hex, on }]. */
  get sources() {
    return SOURCES.map(([id, label, icon]) => ({ id, label, icon, hex: id === "custom" ? pref.custom : seeds[id], on: pref.source === id }));
  },
};
