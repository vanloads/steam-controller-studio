// Looks: every way the 3D controller can be painted goes through this one module.
//  - Finished designs: one JSON spec per design in designs/ (DESIGNS lists them).
//  - Plain colour presets (PRESETS) and the user's own per-part colours and finishes (customSpec)
//    are generated specs, so they use the same path.
//  - Button labels (LABELS) are per-part motifs laid over any look that has none on that part.
// Pictures and text the user places go through decals.js, not here.
//
// Every look is driven by uniforms on a shader patch installed once per material at load
// (installDesignShader), so switching looks never recompiles and the other patches (D-pad arms,
// trackpad dust, decals) keep chaining on top. The patch runs at <map_fragment>, before every
// <color_fragment> add-on. It also owns the press/hover highlight (skHi) and leaves a //@@DECALS
// marker just before it, where decals.js draws, so highlights show over decals too.
// The Skin Maker (skinmaker/bake.js) bakes the same specs onto the flat print kit.
export const MODEL_CREDIT = "Steam Controller CAD © 2026 Valve Corporation, CC BY-NC-SA 4.0";

/** Parts in menu order, and their names in the UI. */
export const PARTS = [
  "Body", "A", "B", "X", "Y", "Dpad", "Steam", "View", "Menu", "Qam", "L3", "R3",
  "LeftPad", "RightPad", "Lb", "Rb", "Lt", "Rt", "L4", "L5", "R4", "R5",
];
export const PART_LABELS = {
  Body: "Shell", Dpad: "D-pad", Steam: "Home button", View: "View", Menu: "Menu", Qam: "Quick access (···)",
  L3: "Left stick", R3: "Right stick", LeftPad: "Left trackpad", RightPad: "Right trackpad",
  Lb: "Left bumper", Rb: "Right bumper", Lt: "Left trigger", Rt: "Right trigger",
  L4: "L4 grip", L5: "L5 grip", R4: "R4 grip", R5: "R5 grip",
};

/** Finishes offered for your own colours. */
export const PLAIN_FINISH = {
  matte: { roughness: 0.85, metalness: 0, clearcoat: 0, clearcoatRoughness: 0 },
  satin: { roughness: 0.55, metalness: 0, clearcoat: 0.25, clearcoatRoughness: 0.5 },
  gloss: { roughness: 0.32, metalness: 0, clearcoat: 1, clearcoatRoughness: 0.08 },
  metal: { roughness: 0.32, metalness: 0.9, clearcoat: 0.4, clearcoatRoughness: 0.2 },
};
const DEFAULT_COLOR = "#2a292e";

/** Plain colour looks: shell + every input. */
export const PRESETS = [
  { id: "original", name: "Original", shell: "#2a292e", buttons: "#2a292e", finish: "satin" },
  { id: "arctic", name: "Arctic", shell: "#ecebf1", buttons: "#d8d4e0", finish: "satin" },
  { id: "lavender", name: "Lavender", shell: "#cbbcf2", buttons: "#9c86da", finish: "satin" },
  { id: "grape", name: "Grape", shell: "#3b2a6c", buttons: "#7a5ce0", finish: "gloss" },
  { id: "midnight", name: "Midnight", shell: "#16141c", buttons: "#8d6ff0", finish: "gloss" },
  { id: "steam", name: "Steam", shell: "#1b2838", buttons: "#66c0f4", finish: "satin" },
  { id: "coral", name: "Coral", shell: "#f3c0b3", buttons: "#e0705a", finish: "matte" },
  { id: "titanium", name: "Titanium", shell: "#b7b4c0", buttons: "#7f7b8a", finish: "metal" },
];
/** Finished designs (JSON in designs/) then the plain presets; ids are unique across both. */
export const DESIGNS = [
  ...[
    ["stock", "Stock"],
    // Retro: inspired by classic console pads
    ["grey-brick", "Grey Brick"], ["super-sixteen", "Super Sixteen"], ["super-lavender", "Super Lavender"],
    ["indigo-cube", "Indigo Cube"], ["sixty-four", "Sixty-Four"], ["pocket-dmg", "Pocket DMG"],
    ["vice-nights", "Vice Nights"], ["retro-16", "Retro 16"], ["chrome-noir", "Chrome Noir"],
    ["atomic", "Atomic"], ["synthwave-grid", "Synthwave Grid"], ["arctic-camo", "Arctic Camo"],
    ["carbon-volt", "Carbon Volt"], ["nebula", "Nebula"], ["koi-wave", "Koi Wave"], ["panda", "Panda"],
    // Miami noir: all-over neon prints (image-tile patterns), then a '99 GT1 race livery
    ["neon-motel", "Neon Motel"], ["vice-static", "Vice Static"], ["bloodline-sunset", "Bloodline Sunset"],
    ["silver-endurance", "Silver Endurance"],
    // Gummies: see-through candy shells in the Atomic family
    ["cherry-drop", "Cherry Drop"], ["sour-apple", "Sour Apple"], ["razz-shark", "Razz Shark"],
    // Pop-culture moods: famous moments evoked through palette, finish and pattern only
    ["green-cascade", "Green Cascade"], ["lit-floor", "Lit Floor"], ["centre-court", "Centre Court"],
    ["two-minds", "Two Minds"], ["sea-of-dust", "Sea of Dust"],
  ].map(([id, name]) => ({ id, name, thumb: `designs/thumbs/${id}.jpg` })),
  ...PRESETS.map((p) => ({ id: p.id, name: p.name, plain: p })),
];

export function normalizeHex(hex) {
  let s = String(hex ?? "").trim().toLowerCase();
  if (/^#?[0-9a-f]{3}$/.test(s)) s = s.replace("#", "").split("").map((c) => c + c).join("");
  const m = /^#?([0-9a-f]{6})$/.exec(s);
  return m ? "#" + m[1] : null;
}
/** Relative luminance (WCAG) of a hex colour. */
function luminance(hex) {
  const v = parseInt((normalizeHex(hex) ?? "#000000").slice(1), 16);
  const lin = (c) => { c /= 255; return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4; };
  return 0.2126 * lin(v >> 16) + 0.7152 * lin((v >> 8) & 255) + 0.0722 * lin(v & 255);
}
/** Light or dark label colour, whichever reads on this part colour. */
const contrastColor = (hex) => (luminance(hex) > 0.3 ? "#1b1a1f" : "#c9ccd2");
/** WCAG contrast ratio of two hex colours (1..21). */
function contrastRatio(a, b) {
  const la = luminance(a), lb = luminance(b);
  return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
}
/**
 * A legend colour for a part colour: a soft light or dark grey, whichever contrasts more, and pure
 * white or black if that still falls under 3:1 (the WCAG ratio for graphics).
 */
function legendColor(hex) {
  const best = (cands) => cands.reduce((a, c) => (contrastRatio(c, hex) > contrastRatio(a, hex) ? c : a));
  const soft = best(["#d6d9de", "#1b1a1f"]);
  return contrastRatio(soft, hex) >= 3 ? soft : best(["#ffffff", "#000000"]);
}

/**
 * A design spec from your own colours: parts = { part: { color, finish } } (missing parts get the
 * default). Uses the app's own lighting, as plain colours always did.
 */
export function customSpec(parts = {}, name = "Custom") {
  const out = {};
  for (const p of PARTS) {
    const e = parts[p] ?? {};
    const finish = PLAIN_FINISH[e.finish] ? e.finish : "satin";
    out[p] = { color: normalizeHex(e.color) ?? DEFAULT_COLOR, finish, ...PLAIN_FINISH[finish] };
  }
  return { name, lighting: "app", defaults: { color: DEFAULT_COLOR, finish: "satin" }, parts: out };
}
/** Spec for a plain preset (shell colour, one colour for every input). */
function presetSpec(p) {
  const parts = Object.fromEntries(PARTS.map((n) => [n, { color: n === "Body" ? p.shell : p.buttons, finish: p.finish }]));
  return { ...customSpec(parts, p.name), id: p.id };
}

/**
 * "Label the buttons": the motif each input gets when the look has none there. Wherever Valve's
 * own legend exists (designs/legends/, traced from Valve's CAD package) it is drawn 1:1 from that.
 */
const LABELS = {
  A: { motif: "legend" }, B: { motif: "legend" }, X: { motif: "legend" }, Y: { motif: "legend" },
  Dpad: { motif: "dpad" }, View: { motif: "legend" }, Menu: { motif: "legend" },
  Qam: { motif: "legend" }, Steam: { motif: "legend" },
};
/** With "bumpers, triggers and grips too" (grips: Valve's engraved letters, inked so they read). */
const LABELS_EXTENDED = {
  ...Object.fromEntries(["Lb", "Rb", "Lt", "Rt"].map((p) => [p, { motif: "text", text: p.toUpperCase(), size: 0.24, weight: 700 }])),
  ...Object.fromEntries(["L4", "L5", "R4", "R5"].map((p) => [p, { motif: "legend" }])),
};
/** Label motifs for a labels setting ({ extended } or null). */
const labelMotifs = (labels) => (labels ? { ...LABELS, ...(labels.extended ? LABELS_EXTENDED : {}) } : {});

const GROUPS = {
  "@abxy": ["A", "B", "X", "Y"],
  "@sys": ["View", "Menu", "Steam", "Qam"],
  "@face": ["A", "B", "X", "Y", "Dpad", "View", "Menu", "Steam", "Qam"],
  "@sticks": ["L3", "R3"],
  "@pads": ["LeftPad", "RightPad"],
  "@bumpers": ["Lb", "Rb"],
  "@triggers": ["Lt", "Rt"],
  "@shoulders": ["Lb", "Rb", "Lt", "Rt"],
  "@paddles": ["L4", "L5", "R4", "R5"],
};
const matches = (sel, name) => sel === "*" || sel === name || (sel === "@inputs" && name !== "Body") || (GROUPS[sel] || []).includes(name);
function selects(list, name) {
  let hit = false;
  for (const s of Array.isArray(list) ? list : [list]) {
    if (s.startsWith("-")) { if (matches(s.slice(1), name)) hit = false; } else if (matches(s, name)) hit = true;
  }
  return hit;
}

const FINISH = {
  matte: { roughness: 0.82, metalness: 0, clearcoat: 0 },
  soft: { roughness: 0.95, metalness: 0, clearcoat: 0, envMapIntensity: 0.6 },
  satin: { roughness: 0.5, metalness: 0, clearcoat: 0.25, clearcoatRoughness: 0.5 },
  gloss: { roughness: 0.3, metalness: 0, clearcoat: 1, clearcoatRoughness: 0.12 },
  candy: { roughness: 0.22, metalness: 0.0, clearcoat: 1, clearcoatRoughness: 0.06, sheen: 0 },
  metal: { roughness: 0.32, metalness: 1, clearcoat: 0 },
  chrome: { roughness: 0.1, metalness: 1, clearcoat: 0.6, clearcoatRoughness: 0.05 },
  translucent: { roughness: 0.2, metalness: 0, clearcoat: 1, clearcoatRoughness: 0.05, transmission: 0.85, thickness: 0.012, ior: 1.5 },
};
/** Nearest plain finish, so leaving a design keeps a similar look. */
const CUSTOM_FINISH = { matte: "matte", soft: "matte", satin: "satin", gloss: "gloss", candy: "gloss", translucent: "gloss", metal: "metal", chrome: "metal" };
const PAT = { halftone: 1, scanlines: 2, grid: 3, carbon: 4, camo: 5, seigaiha: 6, stars: 7, nebula: 8, image: 9, rain: 10 };
/** Patterns that move: the 3D view keeps redrawing (while shown) when a look uses one. */
const ANIMATED = new Set(["rain"]);
/** How an image tile combines with the colour under it (pattern.blend). */
const BLEND = { normal: 0, multiply: 1, screen: 2 };
/** Material properties a design may set; restored to these when it is taken off. */
const PHYS_DEFAULTS = { transmission: 0, thickness: 0, ior: 1.5, envMapIntensity: 1, iridescence: 0, sheen: 0, specularIntensity: 1, attenuationDistance: Infinity };
const PHYS_KEYS = ["roughness", "metalness", "clearcoat", "clearcoatRoughness", "transmission", "thickness", "ior", "envMapIntensity", "iridescence", "sheen", "specularIntensity"];

// ------------------------------------------------------------------ shader patch
const VERT_HEAD = /* glsl */`
varying vec3 vSkWorld; varying vec3 vSkWN; varying vec2 vSkUv; varying float vSkCap;
uniform mat4 skRootInv;
#ifdef SK_CAP
attribute float _cap;
#endif
`;
const VERT_BODY = /* glsl */`
vSkWorld = (skRootInv * modelMatrix * vec4(transformed, 1.0)).xyz; // model space: stays put when the model turns
vSkWN = normalize(mat3(skRootInv) * mat3(modelMatrix) * objectNormal);
vSkUv = uv;
#ifdef SK_CAP
vSkCap = _cap;
#else
vSkCap = 0.0;
#endif
`;
const FRAG_HEAD = /* glsl */`
varying vec3 vSkWorld; varying vec3 vSkWN; varying vec2 vSkUv; varying float vSkCap;
uniform float skOn; uniform vec3 skHi; uniform float skHiAmt;
uniform vec3 skBoxC; uniform vec3 skBoxH;
uniform vec3 skStops[8]; uniform float skPos[8]; uniform int skN; uniform int skGType; uniform float skGradOn;
uniform vec2 skDir; uniform vec2 skCenter; uniform float skRadius;
uniform float skGMix; uniform float skOffset; uniform float skLift; uniform vec3 skTint; uniform float skScaleT;
uniform int skPat; uniform int skPatSpace;
uniform vec3 skPatA; uniform vec3 skPatB; uniform float skPatOp; uniform float skPatScale; uniform float skPatEm; uniform vec4 skPatP;
uniform vec3 skNeonC; uniform float skNeonI; uniform float skNeonP; uniform float skNeonRim; uniform float skNeonF; uniform float skNeonGrad;
uniform sampler2D skDecal; uniform float skDecalEm; uniform float skDecalOp; uniform float skGlow;
uniform sampler2D skPatTex; uniform vec3 skPatTint; uniform float skTime;
float skHash(vec2 p) { p = fract(p * vec2(123.34, 456.21)); p += dot(p, p + 45.32); return fract(p.x * p.y); }
float skNoise(vec2 p) { vec2 i = floor(p), f = fract(p); f = f * f * (3.0 - 2.0 * f);
  return mix(mix(skHash(i), skHash(i + vec2(1, 0)), f.x), mix(skHash(i + vec2(0, 1)), skHash(i + vec2(1, 1)), f.x), f.y); }
float skFbm(vec2 p) { float a = 0.5, s = 0.0; for (int i = 0; i < 5; i++) { s += a * skNoise(p); p = p * 2.03 + 11.7; a *= 0.5; } return s; }
float skT() {
  vec3 pn = (vSkWorld - skBoxC) / skBoxH;
  float t;
  if (skGType == 1) t = length((pn.xy - skCenter) * vec2(skBoxH.x / skBoxH.y, 1.0)) / skRadius;
  else t = 0.5 + 0.5 * dot(pn.xy, skDir) / (abs(skDir.x) + abs(skDir.y));
  return (t - 0.5) * skScaleT + 0.5 + skOffset;
}
vec3 skGrad(float t) {
  t = clamp(t, 0.0, 1.0); vec3 c = skStops[0];
  for (int i = 1; i < 8; i++) { if (i >= skN) break;
    float a = skPos[i - 1], b = skPos[i]; float k = clamp((t - a) / max(b - a, 1e-4), 0.0, 1.0);
    k = k * k * (3.0 - 2.0 * k); c = mix(c, skStops[i], k); }
  return c;
}
vec2 skPatCoord() {
  if (skPatSpace == 0) return vSkUv * skPatScale;
  vec3 n = abs(vSkWN); vec3 p = vSkWorld * 1000.0 / skPatScale;
  return (n.z >= n.x && n.z >= n.y) ? p.xy : ((n.x >= n.y) ? p.zy : p.xz);
}
// Image tile (pattern "image"): uv space samples the part's top; world space blends three planar
// projections by the normal (triplanar), so the tile flows over curves and across parts.
vec4 skTile(vec2 p) { vec2 r = vec2(skPatP.x * p.x - skPatP.y * p.y, skPatP.y * p.x + skPatP.x * p.y); return texture2D(skPatTex, r); }
vec4 skImage() {
  vec4 c = vec4(0.0);
  if (skPatSpace == 0) c = skTile(vSkUv * skPatScale);
  else {
    vec3 p = vSkWorld * 1000.0 / skPatScale; vec3 w = pow(abs(vSkWN), vec3(4.0)); w /= (w.x + w.y + w.z + 1e-5);
    c = skTile(p.xy) * w.z + skTile(vec2(p.z, p.y)) * w.x + skTile(p.xz) * w.y;
  }
  return c;
}
// Pattern "rain": columns of glyphs falling down the model (world y). Each column has its own
// speed, trail length and gap; a trail fades behind a bright head and its glyphs flicker. skPatTex
// is the glyph sheet (8x8 cells, glyphAtlas); skPatP = (rows per second, glyph changes per second,
// cell height / width, 0); skPatA = trail colour, skPatB = head colour. Returns (brightness, head).
vec2 skRain(vec2 p, out vec4 glyph) {
  p.y /= skPatP.z;
  float col = floor(p.x), row = floor(p.y);
  float h1 = skHash(vec2(col, 3.1)), h2 = skHash(vec2(col, 9.7)), h3 = skHash(vec2(col, 5.3));
  float len = mix(6.0, 22.0, h2), period = len + mix(4.0, 22.0, h3);
  float d = mod(row + skTime * skPatP.x * mix(0.55, 1.45, h1) + h3 * 97.0, period); // rows above the head
  float lit = d < len ? pow(1.0 - d / len, 1.6) : 0.0;
  float idx = floor(skHash(vec2(col * 1.7 + row, floor(skTime * skPatP.y * mix(0.4, 1.6, skHash(vec2(col, row)))) + row * 0.3)) * 64.0);
  vec2 cell = vec2(mod(idx, 8.0), floor(idx / 8.0));
  vec2 f = fract(p);
  vec2 g = p / 8.0; // smooth coordinates for the mip level (fract() jumps at cell edges)
  glyph = textureGrad(skPatTex, vec2((cell.x + f.x) / 8.0, 1.0 - (cell.y + 1.0 - f.y) / 8.0), dFdx(g), dFdy(g));
  return vec2(lit, smoothstep(1.5, 0.0, d));
}
float skSeig(vec2 p) {
  float j0 = floor((p.y - 1.0) * 2.0);
  for (int k = 0; k < 6; k++) {
    float j = j0 + float(k); float ox = mod(j, 2.0); vec2 c = vec2(floor((p.x - ox) * 0.5 + 0.5) * 2.0 + ox, j * 0.5);
    float d = length(p - c);
    if (d < 1.0) { float r = fract(d * skPatP.x); float w = skPatP.y; float fw = fwidth(d * skPatP.x) + 1e-4;
      return smoothstep(w + fw, w, abs(r - 0.5) * 2.0 ) * step(0.08, d); }
  }
  return 0.0;
}
`;
// After <map_fragment>: the design's colour (gradient, pattern, decal), then the press/hover highlight.
const FRAG_COLOR = /* glsl */`
float skPatMask = 0.0; vec3 skPatCol = vec3(0.0); vec4 skDec = vec4(0.0);
if (skOn > 0.5) {
  vec3 skC = diffuseColor.rgb;
  if (skGradOn > 0.5) { vec3 g = skGrad(skT()) * skTint * skLift; skC = mix(skC, g, skGMix); }
  if (skPat > 0) {
    vec2 p = skPatCoord();
    if (skPat == 1) {
      vec2 q = mat2(0.7071, -0.7071, 0.7071, 0.7071) * p; vec2 f = fract(q) - 0.5; float d = length(f);
      float ramp = skPatP.z > 0.5 ? clamp(skT(), 0.0, 1.0) : clamp(vSkUv.y, 0.0, 1.0); if (skPatP.w > 0.5) ramp = 1.0 - ramp;
      float r = mix(skPatP.x, skPatP.y, ramp); float aa = fwidth(d) + 1e-4;
      skPatMask = 1.0 - smoothstep(r - aa, r + aa, d); skPatCol = skPatA;
    } else if (skPat == 2) {
      float s = abs(fract(p.y) - 0.5) * 2.0; float aa = fwidth(p.y) * 2.0 + 1e-4;
      skPatMask = smoothstep(skPatP.x + aa, skPatP.x, s); skPatCol = skPatA;
    } else if (skPat == 3) {
      vec2 g = abs(fract(p - 0.5) - 0.5) / (fwidth(p) + 1e-4); float l = min(g.x, g.y);
      skPatMask = 1.0 - smoothstep(skPatP.x, skPatP.x + 1.0, l); skPatCol = skPatA;
    } else if (skPat == 4) {
      vec2 cell = floor(p); vec2 f = fract(p); float o = mod(floor((cell.x + cell.y) * 0.5), 2.0);
      float along = o > 0.5 ? f.x : f.y; float across = o > 0.5 ? f.y : f.x;
      float m = (0.35 + 0.65 * sin(across * 3.14159)) * (0.75 + 0.25 * sin(along * 3.14159));
      skC = mix(skPatA, skPatB, m);
    } else if (skPat == 5) {
      vec2 q = p; if (skPatP.w > 0.0) q = floor(q * skPatP.w) / skPatP.w;
      float n1 = skFbm(q), n2 = skFbm(q * 1.3 + 17.3);
      skC = mix(skC, skPatA, smoothstep(skPatP.x - 0.004, skPatP.x + 0.004, n1) * skPatOp);
      skC = mix(skC, skPatB, smoothstep(skPatP.y - 0.004, skPatP.y + 0.004, n2) * skPatOp);
    } else if (skPat == 6) {
      skPatMask = skSeig(p); skPatCol = skPatA;
    } else if (skPat == 7) {
      vec2 cell = floor(p); vec2 f = fract(p) - 0.5; float h = skHash(cell);
      vec2 jit = vec2(skHash(cell + 7.1), skHash(cell + 3.3)) - 0.5; float d = length(f - jit * 0.7);
      float sz = skPatP.x * (0.4 + h * 1.2);
      skPatMask = step(skPatP.y, h) * smoothstep(sz, 0.0, d); skPatCol = mix(skPatA, skPatB, skHash(cell + 1.9));
    } else if (skPat == 8) {
      float n = skFbm(p + skFbm(p * 0.7) * 1.8); float st = skHash(floor(p * 18.0));
      skC = mix(skC, mix(skPatA, skPatB, smoothstep(0.35, 0.75, skFbm(p * 0.6 + 4.0))), smoothstep(0.38, 0.8, n) * skPatOp);
      vec2 f = fract(p * 18.0) - 0.5; skPatMask = step(0.965, st) * smoothstep(0.22, 0.0, length(f)); skPatCol = vec3(1.0);
    } else if (skPat == 9) {
      vec4 tx = skImage(); vec3 tc = tx.rgb * skPatTint;
      skPatCol = skPatP.z > 1.5 ? 1.0 - (1.0 - skC) * (1.0 - tc) : (skPatP.z > 0.5 ? skC * tc : tc);
      skPatMask = tx.a;
    } else if (skPat == 10) {
      vec4 gl; vec2 r = skRain(p, gl);
      skPatCol = mix(skPatA, skPatB, r.y); skPatMask = gl.a * max(r.x, r.y);
    }
    if (skPat == 8) skC = mix(skC, skPatCol, skPatMask);
    else if (skPat != 4 && skPat != 5) skC = mix(skC, skPatCol, skPatMask * skPatOp);
  }
  if (skDecalOp > 0.0) {
    vec2 u = vSkUv; float inside = step(0.0, u.x) * step(u.x, 1.0) * step(0.0, u.y) * step(u.y, 1.0);
    float capM = smoothstep(0.55, 0.95, vSkCap) * inside;
    skDec = texture2D(skDecal, clamp(u, 0.0, 1.0)); skDec.a *= capM * skDecalOp;
    skC = mix(skC, skDec.rgb, skDec.a);
  }
  diffuseColor.rgb = skC;
}
//@@DECALS
diffuseColor.rgb = mix(diffuseColor.rgb, skHi, skHiAmt); // press / hover highlight, over everything above
`;
const FRAG_EMIT = /* glsl */`
if (skOn > 0.5) {
  if (skNeonI > 0.0) {
    vec3 V = normalize(vViewPosition); float fr = pow(1.0 - clamp(abs(dot(normal, V)), 0.0, 1.0), skNeonP);
    float rim = (1.0 - smoothstep(0.15, 0.85, vSkCap)) * skNeonRim;
    vec3 nc = skNeonC;
    if (skGradOn > 0.5) nc = mix(nc, skGrad(skT()) * 1.2, skNeonGrad);
    totalEmissiveRadiance += nc * skNeonI * max(fr * skNeonF, rim) * skGlow;
  }
  totalEmissiveRadiance += skPatCol * skPatMask * skPatEm * skGlow;
  totalEmissiveRadiance += skDec.rgb * skDec.a * skDecalEm * skGlow;
}
`;

let blankTex = null;
// Image tiles (pattern "image"), by src: { tex (null until loaded), ready (Promise) }. Shared by
// every material and renderer; loaded once. Until a tile is in, its parts sample the blank texture.
const tiles = new Map();
const tileWant = new WeakMap(); // design uniforms -> src of the tile they show
function loadTile(THREE, src) {
  if (tiles.has(src)) return tiles.get(src);
  const t = { tex: null, users: new Set() };
  t.ready = new Promise((resolve) => {
    const img = new Image();
    img.crossOrigin = "anonymous";
    img.onload = () => {
      let image = img;
      // SVG tiles: rasterised at 1024 px on the long side (no natural size to trust).
      if (/\.svg(\?|$)/i.test(src) || !img.naturalWidth) {
        const k = 1024 / Math.max(img.naturalWidth || 1024, img.naturalHeight || 1024);
        image = document.createElement("canvas");
        image.width = Math.round((img.naturalWidth || 1024) * k); image.height = Math.round((img.naturalHeight || 1024) * k);
        image.getContext("2d").drawImage(img, 0, 0, image.width, image.height);
      }
      const tex = new THREE.Texture(image);
      tex.colorSpace = THREE.SRGBColorSpace; tex.wrapS = tex.wrapT = THREE.RepeatWrapping;
      tex.anisotropy = 8; tex.generateMipmaps = true; tex.minFilter = THREE.LinearMipmapLinearFilter;
      tex.needsUpdate = true;
      t.tex = tex;
      for (const u of t.users) if (tileWant.get(u) === src) u.skPatTex.value = tex;
      t.users.clear();
      resolve(true);
    };
    img.onerror = () => { console.warn(`Couldn't load the pattern tile ${src}`); t.users.clear(); resolve(false); };
    img.src = src;
  });
  tiles.set(src, t);
  return t;
}
let rootInv = null; // shared { value: Matrix4 }: inverse of the model root's world matrix
const timeU = { value: 0 }; // shared clock (seconds) for animated patterns; 0 in the Skin Maker's bake
let atlas = null;
/**
 * The glyph sheet for pattern "rain": 64 glyphs in 8x8 cells, white on clear, drawn once from
 * system fonts (half-width katakana, mirrored, plus digits) so no font or image ships with it.
 */
function glyphAtlas(THREE) {
  if (atlas) return atlas;
  const N = 8, S = 64, c = document.createElement("canvas");
  c.width = c.height = N * S;
  const g = c.getContext("2d");
  const kana = Array.from({ length: 54 }, (_, i) => String.fromCharCode(0xff66 + i));
  const glyphs = [...kana, ..."0123456789"];
  g.fillStyle = "#fff"; g.textAlign = "center"; g.textBaseline = "middle";
  g.font = `${Math.round(S * 0.78)}px "MS Gothic", "Yu Gothic", "Noto Sans CJK JP", "Noto Sans Mono CJK JP", monospace`;
  glyphs.forEach((ch, i) => {
    g.save();
    g.translate((i % N) * S + S / 2, Math.floor(i / N) * S + S / 2);
    if (i < kana.length) g.scale(-1, 1); // the kana run mirrored, as in the films' code rain
    g.fillText(ch, 0, 0);
    g.restore();
  });
  atlas = new THREE.CanvasTexture(c);
  atlas.generateMipmaps = true; atlas.minFilter = THREE.LinearMipmapLinearFilter; atlas.anisotropy = 8;
  return atlas;
}
/** Call when the model root moves (gyro follow), so designs stay painted on in model space. */
export function setDesignRoot(matrixWorld) { rootInv?.value.copy(matrixWorld).invert(); }
/** Run `fn` with designs painted in plain model space (the Skin Maker's bake), then restore. */
export function withDesignRootIdentity(fn) {
  if (!rootInv) return fn();
  const saved = rootInv.value.clone();
  rootInv.value.identity();
  try { return fn(); } finally { rootInv.value.copy(saved); }
}
/**
 * Drop the GPU copies of the shared textures (blank + image tiles). Every renderer that uploads one
 * adds a 'dispose' listener, which keeps that renderer (and its GL context) reachable; the Skin
 * Maker's throw-away bake renderer calls this when done. three.js uploads them again on next use.
 */
export function releaseSharedTextures() { blankTex?.dispose(); for (const t of tiles.values()) t.tex?.dispose(); }

/**
 * Chain a shader patch onto a material: `patch(shader)` runs after the patches already on it and
 * `keyTag` is added to its program cache key. Also used by decals.js and wisp.js.
 */
export function patchShader(mat, keyTag, patch) {
  const prev = mat.onBeforeCompile, prevKey = mat.customProgramCacheKey;
  mat.onBeforeCompile = function (sh, r) { prev.call(this, sh, r); patch(sh); };
  mat.customProgramCacheKey = function () {
    // three's default key is the source of onBeforeCompile: let the earlier key see the earlier hook
    const mine = this.onBeforeCompile; this.onBeforeCompile = prev;
    try { return prevKey.call(this) + keyTag; } finally { this.onBeforeCompile = mine; }
  };
  mat.needsUpdate = true;
}

/**
 * Patch a mesh's material once (call before other modules chain their own patches). Returns the
 * uniforms, also kept on material.userData.design; all off until a design is applied.
 */
export function installDesignShader(THREE, mat, geometry) {
  if (!blankTex) { blankTex = new THREE.DataTexture(new Uint8Array([0, 0, 0, 0]), 1, 1); blankTex.needsUpdate = true; }
  const hasCap = !!geometry.attributes._cap;
  const C = () => new THREE.Color(0, 0, 0);
  rootInv ??= { value: new THREE.Matrix4() };
  const u = {
    skRootInv: rootInv,
    skOn: { value: 0 }, skHi: { value: C() }, skHiAmt: { value: 0 },
    skBoxC: { value: new THREE.Vector3() }, skBoxH: { value: new THREE.Vector3(1, 1, 1) },
    skStops: { value: Array.from({ length: 8 }, C) }, skPos: { value: new Array(8).fill(0) },
    skN: { value: 1 }, skGType: { value: 0 }, skGradOn: { value: 0 },
    skDir: { value: new THREE.Vector2(1, 0) }, skCenter: { value: new THREE.Vector2() }, skRadius: { value: 1.2 },
    skGMix: { value: 1 }, skOffset: { value: 0 }, skLift: { value: 1 }, skTint: { value: new THREE.Color(1, 1, 1) }, skScaleT: { value: 1 },
    skPat: { value: 0 }, skPatSpace: { value: 1 },
    skPatA: { value: C() }, skPatB: { value: C() }, skPatOp: { value: 1 }, skPatScale: { value: 1 }, skPatEm: { value: 0 },
    skPatP: { value: new THREE.Vector4() },
    skNeonC: { value: C() }, skNeonI: { value: 0 }, skNeonP: { value: 3 }, skNeonRim: { value: 0 }, skNeonF: { value: 1 }, skNeonGrad: { value: 0 },
    skDecal: { value: blankTex }, skDecalEm: { value: 0 }, skDecalOp: { value: 0 },
    skGlow: { value: 1 }, // emissive gain: the 3D view's HDR pipeline raises it so glow reaches the bloom
    skPatTex: { value: blankTex }, skPatTint: { value: new THREE.Color(1, 1, 1) },
    skTime: timeU,
  };
  patchShader(mat, "|design" + (hasCap ? "C" : ""), (sh) => {
    Object.assign(sh.uniforms, u);
    if (hasCap) sh.defines = { ...(sh.defines || {}), SK_CAP: "" };
    sh.vertexShader = VERT_HEAD + sh.vertexShader.replace("#include <worldpos_vertex>", "#include <worldpos_vertex>\n" + VERT_BODY);
    sh.fragmentShader = FRAG_HEAD + sh.fragmentShader
      .replace("#include <map_fragment>", "#include <map_fragment>\n" + FRAG_COLOR)
      .replace("#include <emissivemap_fragment>", "#include <emissivemap_fragment>\n" + FRAG_EMIT);
  });
  return (mat.userData.design = u);
}

// ------------------------------------------------------------------ motifs (canvas)
function palm(g, x, y, h, lean, col) {
  g.fillStyle = col; g.strokeStyle = col;
  const tx = x + lean * h, ty = y - h;
  g.beginPath(); g.moveTo(x - h * 0.035, y); g.quadraticCurveTo(x + lean * h * 0.2, y - h * 0.55, tx - h * 0.012, ty);
  g.lineTo(tx + h * 0.012, ty); g.quadraticCurveTo(x + lean * h * 0.2 + h * 0.04, y - h * 0.55, x + h * 0.035, y); g.fill();
  const fronds = [[-2.6, 0.55], [-2.1, 0.62], [-1.5, 0.5], [-0.9, 0.42], [-0.35, 0.5], [0.1, 0.58], [0.55, 0.5]];
  for (const [a0, len] of fronds) {
    const L = h * len, ang = a0 + lean * 0.4;
    const ex = tx + Math.cos(ang) * L, ey = ty + Math.sin(ang) * L * 0.55 + L * 0.35;
    const mx = tx + Math.cos(ang) * L * 0.5, my = ty + Math.sin(ang) * L * 0.5 - L * 0.12;
    const nx = -Math.sin(ang) * L * 0.09, ny = Math.cos(ang) * L * 0.09;
    g.beginPath(); g.moveTo(tx, ty); g.quadraticCurveTo(mx + nx, my + ny, ex, ey); g.quadraticCurveTo(mx - nx, my - ny, tx, ty); g.fill();
  }
}
// ------------------------------------------------------------------ Valve legends
// designs/legends/legends.json: per part an SVG path in mm in the part's cap frame (origin = UV
// centre, y down), traced from Valve's drawing / STEP. Drawn at S / uvSizeMm px per mm the legend
// is 1:1 on the model. Motif fields (all optional):
//   part (default: the part it's on), color, opacity, ink (false = no fill, relief only),
//   centre [x, y] mm (y up), height mm, rotation deg (CCW), scale, emboss { depthMm } (< 0 engraved).
let legendData = null; // null until loaded
const legendsReady = fetch(new URL("../designs/legends/legends.json", import.meta.url))
  .then((r) => (r.ok ? r.json() : null)).catch(() => null).then((j) => (legendData = j));

function drawLegend(g, S, d) {
  const L = legendData?.[d.part];
  if (!L) return false;
  const k = S / (d.mm || L.uvSizeMm);                    // canvas px per mm
  const [bx, by] = L.centreMm, [cx, cy] = d.centre ?? L.centreMm;
  const s = (d.height ? d.height / L.heightMm : 1) * (d.scale ?? 1);
  const path = new Path2D(L.path);
  const place = () => {
    g.setTransform(1, 0, 0, 1, 0, 0);
    g.translate(S / 2 + cx * k, S / 2 - cy * k); g.rotate((-(d.rotation ?? L.rotationDeg ?? 0) * Math.PI) / 180);
    g.scale(k * s, k * s); g.translate(-bx, by);
  };
  const ink = d.ink !== false && (d.color || L.color);
  const emb = d.emboss === undefined ? L.emboss : d.emboss;
  g.save(); place();
  if (ink) { g.globalAlpha = 1; g.fillStyle = d.color || L.color; g.fill(path, "evenodd"); }
  if (emb && emb.depthMm) {
    // Relief cue, light from the controller's top: an engraved glyph has a shaded floor, a dark band
    // under its top edge and a lit band above its bottom edge (reversed when raised).
    const dir = emb.depthMm < 0 ? 1 : -1, o = Math.min(Math.abs(emb.depthMm), 0.3) * 0.45; // mm
    g.save(); g.clip(path, "evenodd");
    if (!ink) { g.fillStyle = "rgba(0,0,0,0.32)"; g.fill(path, "evenodd"); }
    const band = (dy, col) => {
      g.save(); g.translate(0, dy);
      g.fillStyle = col; g.fill(new Path2D(`M-50 -50 H50 V50 H-50 Z ${L.path}`), "evenodd"); g.restore();
    };
    band(dir * o, "rgba(0,0,0,0.55)");          // shadow under the near (top) wall
    band(-dir * o, "rgba(255,255,255,0.16)");   // lit far (bottom) wall
    g.restore();
  }
  g.restore();
  return true;
}

// Motif canvas size for a part `mm` across (its uvSizeMm): at least MOTIF_PX_PER_MM, up to 1024 (the
// trackpads, 36.7 mm, get 1024 = 28 px/mm). The face and system buttons (~9-10 mm) get 512: at full
// zoom they look the same as with 1024, and each such texture is a quarter of the memory.
const MOTIF_PX_PER_MM = 48;
const motifSize = (mm) => (mm > 0 ? Math.min(1024, 2 ** Math.ceil(Math.log2(mm * MOTIF_PX_PER_MM))) : 1024);

/** A motif drawn on an S x S canvas texture: legend, text, sunset, ring, star or dpad. */
function drawMotif(THREE, d, S) {
  const cv = document.createElement("canvas"); cv.width = cv.height = S;
  const g = cv.getContext("2d");
  let later = null;
  if (d.motif === "legend") {
    if (!drawLegend(g, S, d) && !legendData) later = () => drawLegend(g, S, d);
  } else if (d.motif === "text") {
    g.font = `${d.weight || 800} ${Math.round(S * (d.size || 0.5))}px ${d.font || "'Segoe UI', Arial, sans-serif"}`;
    g.textAlign = "center"; g.textBaseline = "middle";
    if (d.glow) { g.shadowColor = d.glow; g.shadowBlur = S * 0.05; }
    if (d.outline) { g.lineWidth = S * 0.02; g.strokeStyle = d.outline; g.strokeText(d.text, S / 2, S * 0.53); }
    g.fillStyle = d.color || "#fff"; g.fillText(d.text, S / 2, S * 0.53);
    if (d.glow) g.fillText(d.text, S / 2, S * 0.53);
  } else if (d.motif === "sunset") {
    const c = d.colors || {};
    const cx = S * 0.5, cy = S * (d.sunY ?? 0.56), R = S * (d.sunR ?? 0.3);
    const sg = g.createLinearGradient(0, cy - R, 0, cy + R);
    sg.addColorStop(0, c.sunTop || "#ffd36e"); sg.addColorStop(1, c.sunBottom || "#ff2d95");
    g.save(); g.beginPath(); g.arc(cx, cy, R, 0, Math.PI * 2); g.clip();
    g.fillStyle = sg; g.fillRect(0, 0, S, S);
    g.globalCompositeOperation = "destination-out";
    for (let i = 0; i < 7; i++) { const y = cy + R * (0.05 + i * 0.16), h = R * (0.03 + i * 0.022); g.fillRect(0, y, S, h); }
    g.restore();
    if (c.horizon) { g.fillStyle = c.horizon; g.fillRect(S * 0.06, cy + R * 0.72, S * 0.88, S * 0.012); }
    if (d.palms !== false) {
      palm(g, S * 0.24, S * 0.94, S * 0.6, 0.18, c.palm || "#1a0b2e");
      palm(g, S * 0.8, S * 0.95, S * 0.48, -0.22, c.palm || "#1a0b2e");
      palm(g, S * 0.68, S * 0.96, S * 0.32, 0.1, c.palm || "#1a0b2e");
    }
    if (d.vignette) {
      g.globalCompositeOperation = "destination-in";
      const rg = g.createRadialGradient(cx, S / 2, S * 0.3, cx, S / 2, S * 0.52);
      rg.addColorStop(0, "#000"); rg.addColorStop(1, "rgba(0,0,0,0)"); g.fillStyle = rg; g.fillRect(0, 0, S, S);
    }
  } else if (d.motif === "ring") {
    g.strokeStyle = d.color || "#fff"; g.lineWidth = S * (d.width || 0.03);
    if (d.glow) { g.shadowColor = d.glow; g.shadowBlur = S * 0.04; }
    g.beginPath(); g.arc(S / 2, S / 2, S * (d.radius || 0.4), 0, Math.PI * 2); g.stroke();
  } else if (d.motif === "star") {
    g.fillStyle = d.color || "#fff"; if (d.glow) { g.shadowColor = d.glow; g.shadowBlur = S * 0.05; }
    const R = S * (d.size || 0.3), r = R * 0.42; g.beginPath();
    for (let i = 0; i < 10; i++) { const a = -Math.PI / 2 + i * Math.PI / 5, rr = i % 2 ? r : R; g.lineTo(S / 2 + Math.cos(a) * rr, S / 2 + Math.sin(a) * rr); }
    g.fill();
  } else if (d.motif === "dpad") {
    // one small rounded triangle per arm, pointing outward
    g.fillStyle = d.color || "#c8cbd0"; g.strokeStyle = g.fillStyle; g.lineJoin = "round";
    const dist = S * (d.size || 0.33), r = S * 0.065;
    for (const a of [-Math.PI / 2, 0, Math.PI / 2, Math.PI]) {
      const cx = S / 2 + Math.cos(a) * dist, cy = S / 2 + Math.sin(a) * dist;
      g.beginPath();
      for (let k = 0; k < 3; k++) { const b = a + (k * 2 * Math.PI) / 3; g.lineTo(cx + Math.cos(b) * r, cy + Math.sin(b) * r); }
      g.closePath(); g.lineWidth = r * 0.35; g.stroke(); g.fill();
    }
  }
  const tex = new THREE.CanvasTexture(cv);
  tex.colorSpace = THREE.SRGBColorSpace; tex.anisotropy = 8;
  if (later) legendsReady.then(() => { if (later()) tex.needsUpdate = true; });
  return tex;
}

// Studio environment the designs were made under: dark cyclorama with softboxes.
function studioEnv(THREE) {
  const s = new THREE.Scene();
  s.add(new THREE.Mesh(new THREE.SphereGeometry(10, 32, 16), new THREE.MeshBasicMaterial({ color: 0x1a1a1f, side: THREE.BackSide })));
  const box = (w, h, x, y, z, k) => {
    const m = new THREE.Mesh(new THREE.PlaneGeometry(w, h), new THREE.MeshBasicMaterial({ color: new THREE.Color(k, k, k), side: THREE.DoubleSide }));
    m.position.set(x, y, z); m.lookAt(0, 0, 0); s.add(m);
  };
  box(6, 3, 0, 6, 2, 3.0); box(1.2, 6, -6, 1, 3, 2.2); box(1.2, 6, 6, 1, -1, 2.0); box(8, 1, 0, -4, 6, 0.6); box(4, 2.5, 0, 2, -7, 1.4);
  // The 3D view's overhead key softbox (controller3d.js KEY_DIR, a RectAreaLight there), so the
  // clearcoat and metal reflections show the same light the plastic is lit by.
  box(5, 2, 0.5, 3.7, 3.3, 2.6);
  return s;
}

// ------------------------------------------------------------------ applying
/**
 * meshes: [{ mesh, part }] for every non-socket mesh (Body + inputs); sockets: socket-wall meshes;
 * inside: the shell's dark back-face twin; lights: { key, rim, fill, kick, hemi }.
 * Returns { spec, load(id), apply(spec, { labels, steamLogo }), ready(), colorOf(part), setGlow(g),
 * highlight(mesh, c, amt), releaseGpu(), restoreGpu(roomEnv) }.
 */
export function createDesigns(THREE, { root, renderer, scene, meshes, sockets, inside, lights }) {
  root.updateMatrixWorld(true);
  const box = new THREE.Box3().setFromObject(root);
  const boxC = box.getCenter(new THREE.Vector3()), boxH = box.getSize(new THREE.Vector3()).multiplyScalar(0.5);
  let envs = null;    // { rt, studio, room }: the designs' own studio environment (made on first use) and the view's
  let gpuOff = false; // the 3D view has given its GPU resources back (releaseGpu / restoreGpu)
  const cache = new Map();
  const saved = {
    toneMapping: renderer.toneMapping, exposure: renderer.toneMappingExposure,
    env: scene.environment, envI: scene.environmentIntensity,
    lights: Object.fromEntries(Object.entries(lights).map(([k, l]) => [k, { c: l.color.clone(), i: l.intensity, g: l.groundColor?.clone() }])),
    sockets: sockets.map((s) => s.material.color.clone()),
    inside: inside?.material.color.clone(),
  };
  let currentSpec = null;
  let animated = false; // the look on now has a moving pattern
  let pending = new Set(); // tile loads the last apply() waits on
  const colors = new Map(); // part -> base colour (THREE.Color), for highlights
  const motifs = new Map(); // JSON of a motif -> CanvasTexture (shared by parts, kept while in use)

  /** The spec of a design or preset by id (JSON designs are fetched once). */
  function load(id) {
    const preset = PRESETS.find((p) => p.id === id);
    if (preset) return Promise.resolve(presetSpec(preset));
    if (!cache.has(id)) cache.set(id, fetch(`designs/${id}.json`).then((r) => { if (!r.ok) throw new Error(`designs/${id}.json: ${r.status}`); return r.json(); }));
    return cache.get(id).then((s) => ({ ...s, id }));
  }

  function spec(skin, name) {
    const s = { color: skin.defaults?.color ?? DEFAULT_COLOR, finish: skin.defaults?.finish ?? "satin", ...skin.defaults };
    for (const [sel, v] of Object.entries(skin.parts || {})) if (selects(sel.split(","), name)) Object.assign(s, v);
    return s;
  }
  function motifTexture(d, mm) {
    const S = motifSize(mm), key = S + JSON.stringify(d);
    if (!motifs.has(key)) motifs.set(key, drawMotif(THREE, d, S));
    return motifs.get(key);
  }

  /** Direction of a gradient, radians ("diagonal" is 35 degrees unless it gives an angle). */
  const gradAngle = (gr) => ((gr?.angle ?? (gr?.type === "diagonal" ? 35 : 0)) * Math.PI) / 180;
  /** Gradient colour at the middle of a part (JS copy of skT/skGrad), for its flat colour. */
  function gradAt(gr, per, mesh) {
    const c = new THREE.Box3().setFromObject(mesh).getCenter(new THREE.Vector3()).sub(boxC).divide(boxH);
    let t;
    if (gr.type === "radial") { const ctr = gr.center || [0, 0]; t = Math.hypot((c.x - ctr[0]) * boxH.x / boxH.y, c.y - ctr[1]) / (gr.radius ?? 1.2); }
    else { const a = gradAngle(gr), dx = Math.cos(a), dy = Math.sin(a); t = 0.5 + 0.5 * (c.x * dx + c.y * dy) / (Math.abs(dx) + Math.abs(dy)); }
    t = Math.min(1, Math.max(0, (t - 0.5) * (per.scale ?? 1) + 0.5 + (per.offset ?? 0)));
    const st = gr.stops;
    let col = new THREE.Color(st[0].color);
    for (let i = 1; i < st.length; i++) {
      let k = Math.min(1, Math.max(0, (t - st[i - 1].pos) / Math.max(st[i].pos - st[i - 1].pos, 1e-4)));
      k = k * k * (3 - 2 * k);
      col.lerp(new THREE.Color(st[i].color), k);
    }
    return col.multiply(new THREE.Color(per.tint || "#fff")).multiplyScalar(per.lift ?? 1);
  }

  function applyTo(skin, mesh, name, label, used, steamLogo) {
    const m = mesh.material, u = m.userData.design;
    if (!u) return null;
    const s = spec(skin, name);
    Object.assign(m, PHYS_DEFAULTS, FINISH[s.finish] ?? FINISH.satin);
    for (const k of PHYS_KEYS) if (s[k] !== undefined) m[k] = s[k];
    m.color.set(s.color);
    if (s.attenuationColor) { m.attenuationColor.set(s.attenuationColor); m.attenuationDistance = s.attenuationDistance ?? 0.02; }
    else { m.attenuationColor.set(0xffffff); m.attenuationDistance = Infinity; }
    if (s.sheenColor) m.sheenColor.set(s.sheenColor);

    const gr = skin.gradient;
    const useGrad = !!gr && selects(gr.parts || ["*"], name) && s.gradient !== false;
    let per = {};
    if (useGrad) for (const [sel, v] of Object.entries(gr.perPart || {})) if (selects(sel.split(","), name)) per = { ...per, ...v };
    const stops = (gr?.stops || [{ pos: 0, color: "#000" }]).slice(0, 8);
    const ang = gradAngle(gr);
    u.skBoxC.value.copy(boxC); u.skBoxH.value.copy(boxH);
    for (let i = 0; i < 8; i++) { const st = stops[i] || stops[stops.length - 1]; u.skStops.value[i].set(st.color); u.skPos.value[i] = st.pos; }
    u.skN.value = stops.length; u.skGType.value = gr?.type === "radial" ? 1 : 0; u.skGradOn.value = useGrad ? 1 : 0;
    u.skDir.value.set(Math.cos(ang), Math.sin(ang)); u.skCenter.value.set(...(gr?.center || [0, 0])); u.skRadius.value = gr?.radius ?? 1.2;
    u.skGMix.value = per.mix ?? 1; u.skOffset.value = per.offset ?? 0; u.skLift.value = per.lift ?? 1;
    u.skTint.value.set(per.tint || "#ffffff"); u.skScaleT.value = per.scale ?? 1;
    const flat = useGrad && (per.mix ?? 1) > 0.5 ? gradAt(gr, per, mesh) : new THREE.Color(s.color);
    const hex = "#" + flat.getHexString();

    const pat = s.pattern, neon = s.neon;
    // The look's own motif wins; otherwise the button label (in a colour that reads on the part).
    let decal = s.decal ?? (label ? { color: contrastColor(hex), ...label } : null);
    // The Steam logo switch owns the Steam button's motif: on = Valve's logo (the look's own legend
    // colour if it brings one, else one that contrasts 3:1 with the part), off = nothing there.
    if (name === "Steam" && steamLogo != null) {
      if (!steamLogo) decal = null;
      else if (decal?.motif !== "legend") decal = { motif: "legend", color: legendColor(hex) };
      else if (decal.ink !== false && !decal.color) decal = { ...decal, color: legendColor(hex) };
    }
    // Valve legends are drawn in the part's own millimetres (its uvSizeMm from the model).
    if (decal?.motif === "legend") decal = { ...decal, part: decal.part ?? name, mm: decal.mm ?? mesh.userData?.uvSizeMm };
    u.skPat.value = pat ? PAT[pat.type] ?? 0 : 0; u.skPatSpace.value = pat?.space === "uv" ? 0 : 1;
    u.skPatA.value.set(pat?.color || pat?.colorA || "#ffffff"); u.skPatB.value.set(pat?.colorB || "#000000");
    u.skPatOp.value = pat?.opacity ?? 1; u.skPatScale.value = pat?.scale ?? 1; u.skPatEm.value = pat?.emissive ?? 0;
    u.skPatP.value.set(...(pat?.params || [0.1, 0.4, 0, 0]));
    u.skPatTint.value.set(pat?.tint || "#ffffff");
    tileWant.delete(u); u.skPatTex.value = blankTex;
    if (pat?.type === "image" && pat.src) {
      // params for the shader: cos/sin of the tile's turn, blend mode
      const a = ((pat.rotate ?? 0) * Math.PI) / 180;
      u.skPatP.value.set(Math.cos(a), Math.sin(a), BLEND[pat.blend] ?? 0, 0);
      const t = loadTile(THREE, pat.src);
      tileWant.set(u, pat.src);
      if (t.tex) u.skPatTex.value = t.tex;
      else { t.users.add(u); pending.add(t.ready); }
    } else if (pat?.type === "rain") {
      u.skPatTex.value = glyphAtlas(THREE);
      u.skPatP.value.set(...(pat.params || [7, 3, 1.3, 0]));
    }
    if (ANIMATED.has(pat?.type)) animated = true;
    u.skNeonC.value.set(neon?.color || "#ffffff"); u.skNeonI.value = neon ? neon.intensity ?? 1 : 0; u.skNeonP.value = neon?.power ?? 3;
    u.skNeonRim.value = neon?.rim ?? 0; u.skNeonF.value = neon?.fresnel ?? 1; u.skNeonGrad.value = neon?.fromGradient ? 1 : 0;
    u.skDecal.value = decal ? motifTexture(decal, mesh.userData?.uvSizeMm) : blankTex;
    if (decal) used.add(u.skDecal.value);
    u.skDecalEm.value = decal?.emissive ?? 0; u.skDecalOp.value = decal ? decal.opacity ?? 1 : 0;
    u.skOn.value = 1;
    m.needsUpdate = true; // transmission on/off changes the program
    return { color: hex, finish: CUSTOM_FINISH[s.finish] ?? "satin" };
  }

  function lighting(skin) {
    const { key, rim, fill, kick, hemi } = lights;
    if (skin.lighting === "app") { // the view's own lighting (plain colours)
      renderer.toneMapping = saved.toneMapping; renderer.toneMappingExposure = saved.exposure;
      scene.environment = saved.env; scene.environmentIntensity = saved.envI;
      for (const [k, l] of Object.entries(lights)) { const s = saved.lights[k]; l.color.copy(s.c); l.intensity = s.i; if (s.g) l.groundColor.copy(s.g); }
      return;
    }
    if (!envs && !gpuOff) {
      const pmrem = new THREE.PMREMGenerator(renderer), src = studioEnv(THREE);
      const rt = pmrem.fromScene(src, 0.02);
      pmrem.dispose();
      src.traverse((o) => { o.geometry?.dispose(); o.material?.dispose(); });
      envs = { rt, studio: rt.texture, room: saved.env };
    }
    const L = skin.lighting || {};
    renderer.toneMapping = L.toneMapping === "aces" ? THREE.ACESFilmicToneMapping : THREE.NeutralToneMapping;
    renderer.toneMappingExposure = L.exposure ?? 1;
    scene.environment = envs ? envs[L.envMap || "studio"] ?? envs.studio : saved.env; // (no envs while the GPU is released)
    scene.environmentIntensity = L.env ?? 0.8;
    key.color.set(L.key || "#ffffff"); key.intensity = L.keyIntensity ?? 1.6;
    rim.color.set(L.rim || "#ffffff"); rim.intensity = L.rimIntensity ?? 1.0;
    fill.color.set(L.fill || "#ffffff"); fill.intensity = L.fillIntensity ?? 0.3;
    kick.color.set(L.kick || L.rim || "#ffffff"); kick.intensity = L.kickIntensity ?? 0;
    hemi.color.set(L.sky || "#ffffff"); hemi.groundColor.set(L.ground || "#202020"); hemi.intensity = L.hemi ?? 0.5;
  }

  return {
    /** The spec on now (for the Skin Maker's bake). */
    get spec() { return currentSpec; },
    load,
    /** Base colour of a part under the current look (for highlights), or null. */
    colorOf(part) { return colors.get(part) ?? null; },
    /**
     * Put a look on: a spec (from load() or customSpec()). labels: null or
     * { extended } (button labels on parts the look leaves bare). steamLogo: true (default) puts
     * Valve's Steam logo (legend motif) on the Steam button of any look, false takes it off every
     * look, null leaves the Steam button as the look has it. Returns the flat look of each part,
     * { part: { color, finish } }, which is where your own edits start from. Image tiles load in
     * the background: ready() resolves once this look's are in (re-render then).
     */
    apply(skin, { labels = null, steamLogo = true } = {}) {
      const flat = {}, used = new Set(), lab = labelMotifs(labels);
      pending = new Set();
      animated = false;
      colors.clear();
      for (const { mesh, part } of meshes) {
        const f = applyTo(skin, mesh, part, lab[part], used, steamLogo);
        if (f) { flat[part] ??= f; colors.set(part, mesh.material.color.clone()); }
      }
      for (const [k, t] of motifs) if (!used.has(t)) { t.dispose(); motifs.delete(k); }
      const app = skin.lighting === "app";
      sockets.forEach((s, i) => {
        if (skin.socket) s.material.color.set(skin.socket);
        else if (app) s.material.color.copy(saved.sockets[i]);
        else s.material.color.set("#0b0a0e");
      });
      if (inside) {
        inside.visible = skin.interior !== false;
        if (app && !skin.interiorColor) inside.material.color.copy(saved.inside);
        else inside.material.color.set(skin.interiorColor || "#07060a");
      }
      lighting(skin);
      currentSpec = skin;
      return flat;
    },
    /** The look on now moves (the 3D view then redraws while shown, via tick()). */
    get animated() { return animated; },
    /** Sets the clock of moving patterns (seconds). */
    tick(seconds) { timeU.value = seconds % 3600; },
    /** Resolves once the image tiles of the last apply() have loaded (true if any were waited for). */
    ready() { return Promise.all([...pending]).then((r) => r.length > 0); },
    /**
     * Emissive gain for neon, glowing patterns and glowing decals (1 = as designed). The 3D view
     * raises it when it renders in HDR with bloom, so they glow past paper white like real light.
     */
    setGlow(g) {
      for (const { mesh } of meshes) { const u = mesh.material.userData.design; if (u) u.skGlow.value = g; }
    },
    /** Highlight a part: colour and amount (0 = none). */
    highlight(mesh, color, amt) {
      const u = mesh.material.userData.design;
      if (!u) return;
      u.skHi.value.copy(color); u.skHiAmt.value = amt;
    },
    /** The 3D view is giving its GPU resources back: drop the designs' environment (remade by restoreGpu). */
    releaseGpu() { envs?.rt.dispose(); envs = null; gpuOff = true; },
    /** The GPU is back: `roomEnv` is the view's new environment texture; light the current look again. */
    restoreGpu(roomEnv) {
      gpuOff = false;
      saved.env = roomEnv;
      if (currentSpec) lighting(currentSpec);
    },
  };
}
