// Skin Maker engine: turns an uploaded picture or pattern, or a Studio look, into print-ready art
// for the flat 3M skin kit (skinkit/kit.json), plus the cut files. Stateless apart from two caches
// (the kit and the model); features/skinmaker.js is its only caller in the app.
//
// Kit coordinates are millimetres, y up, origin bottom-left. Each piece has its cut and bleed
// outlines and its surface mesh twice: flat (kit mm) and on the model (metres).
//  - Pictures are composed in 2D straight onto the flat layout: the face plate needs only ~1.5%
//    stretch, so what's on the sheet is what lands on the controller. The trackpad pieces sit in
//    the face plate's openings, so they can continue the same art (piece.to_front).
//  - Looks are baked on the GPU: each flat point is drawn where it lies on the sheet, but coloured
//    by the same shaders as the 3D view at its real 3D position (designs.js, plus the 3D view's
//    placed decals when given). So a bake of Controller3D.look() matches what the 3D view shows.
import * as THREE from "three";
import { MODEL_URL, modelLoader } from "../view3d/model.js";
import { releaseSharedTextures, installDesignShader, createDesigns, withDesignRootIdentity, customSpec, PARTS } from "../view3d/designs.js";

export { MODEL_URL, modelLoader };
export const QUALITY = [
  { min: 600, label: "Excellent", tone: "ok", note: "Sharp even up close." },
  { min: 300, label: "Good", tone: "ok", note: "Print quality. Fine detail stays crisp." },
  { min: 150, label: "Acceptable", tone: "warn", note: "Looks fine at arm's length; small text and edges soften." },
  { min: 0, label: "Too low", tone: "err", note: "Will print blurry or pixelated. Use a bigger image." },
];
export const quality = (dpi) => QUALITY.find((q) => dpi >= q.min);

let kitPromise = null;
export function loadKit() {
  kitPromise ??= fetch("skinkit/kit.json").then((r) => { if (!r.ok) throw new Error(`skinkit/kit.json: ${r.status}`); return r.json(); });
  return kitPromise;
}
let modelPromise = null;
export function loadModel() {
  modelPromise ??= modelLoader().loadAsync(MODEL_URL).then((g) => g.scene);
  return modelPromise;
}

const front = (kit) => kit.pieces.find((p) => p.name === "front");
const pieceOf = (kit, name) => kit.pieces.find((p) => p.name === name) ?? front(kit);

/**
 * The kit as it will be printed: the default pieces (face plate + trackpads), plus the optional
 * ones (the back plate, flagged "optional" in kit.json) when `back` is on. Optional pieces sit
 * above the default layout, so turning them on only makes the sheet taller (size_mm_all).
 * Every function here takes such a view in place of the raw kit.
 */
export function kitView(kit, { back = false, clearance = null } = {}) {
  const hasBack = kit.pieces.some((p) => p.optional);
  // Opening clearance: kit.json pre-bakes a few (clearances_mm), each traced on the controller's
  // surface from the CAD opening edge. Pieces without openings have a single cut.
  const clearances = kit.clearances_mm ?? [];
  const want = clearances.includes(clearance) ? clearance : kit.clearance_mm ?? null;
  const pick = (p) => (want != null && p.cuts?.[String(want)] ? { ...p, cut: p.cuts[String(want)] } : p);
  return {
    ...kit, hasBack, back: back && hasBack, clearance: want, clearances,
    size_mm: back && hasBack ? kit.size_mm_all ?? kit.size_mm : kit.size_mm,
    pieces: kit.pieces.filter((p) => !p.optional || back).map(pick),
  };
}
/** Readable piece names for the UI and spec sheets. */
export const PIECE_LABELS = { front: "Face plate", pad_left: "Left trackpad", pad_right: "Right trackpad", back: "Back plate" };
/** Bleed-area box of one piece (kit mm). */
export const pieceBox = (kit, name = "front") => bbox(pieceOf(kit, name).bleed[0]);
const bbox = (ring) => {
  let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
  for (const [x, y] of ring) { x0 = Math.min(x0, x); y0 = Math.min(y0, y); x1 = Math.max(x1, x); y1 = Math.max(y1, y); }
  return { x0, y0, x1, y1, w: x1 - x0, h: y1 - y0, cx: (x0 + x1) / 2, cy: (y0 + y1) / 2 };
};

/** Pixel size of a piece's bleed area at `dpi` (what an uploaded image should cover); default the face plate. */
export function requiredPixels(kit, dpi, name = "front") {
  const b = pieceBox(kit, name);
  return { w: Math.ceil(b.w / 25.4 * dpi), h: Math.ceil(b.h / 25.4 * dpi), mmW: b.w, mmH: b.h };
}

// ------------------------------------------------------------------ image analysis
/**
 * Looks at a picture and suggests how to wrap it:
 *  tileable  - edges continue into each other (a seamless pattern) -> repeat it
 *  angle     - dominant line direction (deg); patterns with strong lines are turned so the lines
 *              run along the controller's long axis
 *  coherence - 0..1, how strongly lined the picture is
 *  focus     - [u, v] 0..1, where the detail is (crop centre for photos)
 */
export function analyse(img) {
  const S = 192, w0 = img.naturalWidth ?? img.width, h0 = img.naturalHeight ?? img.height;
  const k = S / Math.max(w0, h0), w = Math.max(8, Math.round(w0 * k)), h = Math.max(8, Math.round(h0 * k));
  const g = canvas(w, h).getContext("2d", { willReadFrequently: true });
  g.drawImage(img, 0, 0, w, h);
  const px = g.getImageData(0, 0, w, h).data;
  const L = new Float32Array(w * h);
  let alpha = 0;
  for (let i = 0; i < w * h; i++) { L[i] = 0.2126 * px[i * 4] + 0.7152 * px[i * 4 + 1] + 0.0722 * px[i * 4 + 2]; alpha += px[i * 4 + 3]; }
  const at = (x, y) => L[y * w + x];
  // colour distance between two pixels (brightness alone misses e.g. dark blue vs dark green)
  const cd = (x0, y0, x1, y1) => { const i = (y0 * w + x0) * 4, j = (y1 * w + x1) * 4; return (Math.abs(px[i] - px[j]) + Math.abs(px[i + 1] - px[j + 1]) + Math.abs(px[i + 2] - px[j + 2])) / 3; };
  // Seam test, each direction on its own (a pattern must wrap both ways; a landscape photo's
  // left and right edges often match by chance): wrap-around edge difference vs ordinary
  // neighbour difference.
  let ex = 0, ix = 0, ey = 0, iy = 0;
  for (let y = 0; y < h; y++) { ex += cd(0, y, w - 1, y); for (const x of [w >> 2, w >> 1, (3 * w) >> 2]) ix += cd(x, y, x + 1, y) / 3; }
  for (let x = 0; x < w; x++) { ey += cd(x, 0, x, h - 1); for (const y of [h >> 2, h >> 1, (3 * h) >> 2]) iy += cd(x, y, x, y + 1) / 3; }
  const seamX = (ex / h) / (ix / h + 1), seamY = (ey / w) / (iy / w + 1);
  // Structure tensor (dominant gradient direction) and detail centroid.
  let jxx = 0, jyy = 0, jxy = 0, mx = 0, my = 0, mt = 0;
  for (let y = 1; y < h - 1; y++) for (let x = 1; x < w - 1; x++) {
    const gx = at(x + 1, y) - at(x - 1, y), gy = at(x, y + 1) - at(x, y - 1);
    jxx += gx * gx; jyy += gy * gy; jxy += gx * gy;
    const m = Math.hypot(gx, gy); mx += m * x; my += m * y; mt += m;
  }
  const tr = jxx + jyy, det = Math.sqrt((jxx - jyy) ** 2 + 4 * jxy * jxy);
  const coherence = tr > 0 ? det / tr : 0;
  const gradAngle = 0.5 * Math.atan2(2 * jxy, jxx - jyy) * 180 / Math.PI; // across the lines
  const lineAngle = ((gradAngle + 90 + 180) % 180) - 90;                   // along the lines, -90..90 (y down)
  const focus = mt > 0 ? [0.5 + 0.6 * (mx / mt / w - 0.5), 0.5 + 0.6 * (my / mt / h - 0.5)] : [0.5, 0.5];
  // Average colour of the outer ring: a good backdrop when the picture doesn't cover everything.
  let r = 0, gg = 0, b = 0, n = 0;
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) if (x < 2 || y < 2 || x >= w - 2 || y >= h - 2) { const i = (y * w + x) * 4; r += px[i]; gg += px[i + 1]; b += px[i + 2]; n++; }
  const hex = (v) => Math.round(v / n).toString(16).padStart(2, "0");
  return {
    width: w0, height: h0, tileable: seamX < 1.6 && seamY < 1.6, seam: Math.max(seamX, seamY),
    angle: lineAngle, coherence, focus, edgeColor: `#${hex(r)}${hex(gg)}${hex(b)}`, transparent: alpha / (w * h) < 250,
  };
}

/**
 * Best placement for a picture on this kit (see analyse). Returns settings for compose():
 *  { mode: "cover" | "tile", rotate, scale (mm per image px), cx, cy (kit mm, the picture's
 *    centre), pads: "continue", background }
 */
export function autoPlace(kit, info, name = "front") {
  const b = pieceBox(kit, name);
  // Seamless pattern: repeat it. The tile is as big as 300 dpi allows, kept between 12 and 60 mm so
  // the repeat reads as a pattern. A "pattern" whose tile would be as big as the piece doesn't
  // repeat (a logo with plain edges on a 32 mm trackpad): cover it like a picture instead.
  const tileMm = Math.min(60, Math.max(12, info.width / 300 * 25.4));
  if (info.tileable && tileMm < 0.9 * Math.max(b.w, b.h)) {
    // Strongly lined patterns run along the long axis.
    const rotate = info.coherence > 0.25 ? -Math.round(info.angle) : 0;
    return { mode: "tile", rotate, scale: tileMm / info.width, cx: b.cx, cy: b.cy, pads: "continue", background: info.edgeColor };
  }
  // A picture: keep it upright and cover the whole face plate, cropping as little as possible,
  // with the crop pulled toward where the detail is.
  const scale = Math.max(b.w / info.width, b.h / info.height);
  const spareX = info.width * scale - b.w, spareY = info.height * scale - b.h;
  const cx = b.cx - (info.focus[0] - 0.5) * Math.min(spareX, info.width * scale);
  const cy = b.cy + (info.focus[1] - 0.5) * Math.min(spareY, info.height * scale);
  return {
    mode: "cover", rotate: 0, scale,
    cx: clamp(cx, b.cx - spareX / 2, b.cx + spareX / 2), cy: clamp(cy, b.cy - spareY / 2, b.cy + spareY / 2),
    pads: "continue", background: info.edgeColor,
  };
}
const clamp = (v, a, b) => Math.min(Math.max(v, Math.min(a, b)), Math.max(a, b));

/** Effective print resolution of a placement (dots per inch on the vinyl). */
export const dpiOf = (place) => 25.4 / place.scale;

// ------------------------------------------------------------------ 2D composition
const canvas = (width, height) => Object.assign(document.createElement("canvas"), { width, height });
/** Start a path of closed rings on `g`. */
export function pathOf(g, rings) {
  g.beginPath();
  for (const ring of rings) { ring.forEach(([x, y], i) => (i ? g.lineTo(x, y) : g.moveTo(x, y))); g.closePath(); }
}
/** Affine [a,b,c,d,e,f] (x' = a x + b y + c, y' = d x + e y + f) as a DOMMatrix. */
const affine = ([a, b, c, d, e, f]) => new DOMMatrix([a, d, b, e, c, f]);

const sheetMatrix = (cv, pxPerMm) => new DOMMatrix([pxPerMm, 0, 0, -pxPerMm, 0, cv.height]);
/** A canvas sized for the whole kit at `pxPerMm`, with its context set to kit mm (y up). */
export function kitCanvas(kit, pxPerMm) {
  const [W, H] = kit.size_mm;
  const cv = canvas(Math.round(W * pxPerMm), Math.round(H * pxPerMm));
  return { cv, g: cv.getContext("2d"), base: sheetMatrix(cv, pxPerMm) };
}

/** image px (y down) -> kit mm (y up) for a placement { cx, cy, rotate, scale }. */
const artMatrix = (img, place) => {
  const W = img.naturalWidth ?? img.width, H = img.naturalHeight ?? img.height;
  return new DOMMatrix().translate(place.cx, place.cy).rotate(place.rotate).scale(place.scale, -place.scale).translate(-W / 2, -H / 2);
};

/**
 * Draw pictures onto the kit's bleed areas. `place` (from autoPlace, possibly edited) is the face
 * plate's. Each other piece follows `art[piece.name]` (plain without one):
 *   { kind: "continue" }          the face plate's picture carries on across it (trackpads: they
 *                                 sit in the face plate's openings, piece.to_front)
 *   { kind: "solid" }             plain background colour
 *   { kind: "own", img, place }   its own picture, placed in the piece's own kit mm (autoPlace
 *                                 with the piece's name; place.background fills around it)
 * Returns the canvas (transparent outside the bleed outlines).
 */
export function compose(kit, img, place, pxPerMm, art = {}) {
  const { cv, g, base } = kitCanvas(kit, pxPerMm);
  const draw = (im, pl, m) => {
    g.setTransform(m.multiply(artMatrix(im, pl)));
    g.imageSmoothingQuality = "high";
    if (pl.mode === "tile") {
      g.fillStyle = g.createPattern(im, "repeat");
      const R = 4 * Math.max(kit.size_mm[0], kit.size_mm[1]) / pl.scale; // plenty of repeats
      g.fillRect(-R, -R, 2 * R, 2 * R);
    } else g.drawImage(im, 0, 0);
  };
  for (const piece of kit.pieces) {
    const want = piece.name === "front" ? { kind: "front" } : art[piece.name] ?? { kind: "solid" };
    let kind = want.kind;
    if (kind === "continue" && !piece.to_front) kind = "solid";
    if (kind === "own" && !(want.img && want.place)) kind = "solid";
    g.save();
    g.setTransform(base);
    pathOf(g, piece.bleed);
    g.clip();
    g.fillStyle = (kind === "own" ? want.place.background : null) || place.background || "#000";
    g.fill();
    if (kind === "front") draw(img, place, base);
    else if (kind === "continue") draw(img, place, base.multiply(affine(piece.to_front).inverse())); // front mm -> this piece's mm
    else if (kind === "own") draw(want.img, want.place, base);
    g.restore();
  }
  return cv;
}

/** Cut shapes as an alpha mask (white inside the cut, transparent elsewhere). */
export function cutMask(kit, pxPerMm) {
  const { cv, g, base } = kitCanvas(kit, pxPerMm);
  g.setTransform(base);
  g.fillStyle = "#fff";
  for (const p of kit.pieces) { pathOf(g, p.cut); g.fill("evenodd"); }
  return cv;
}

/** Fill transparent pixels from their neighbours (bake gaps at the bleed edge). */
export function dilate(cv, radiusPx) {
  const tmp = canvas(cv.width, cv.height), t = tmp.getContext("2d");
  for (let r = 1; r <= radiusPx; r *= 2) {
    t.clearRect(0, 0, tmp.width, tmp.height);
    t.drawImage(cv, 0, 0);
    const g = cv.getContext("2d");
    g.save();
    g.globalCompositeOperation = "destination-over";
    for (const [dx, dy] of [[r, 0], [-r, 0], [0, r], [0, -r], [r, r], [-r, -r], [r, -r], [-r, r]]) g.drawImage(tmp, dx, dy);
    g.restore();
  }
  return cv;
}

/**
 * Carry art past each piece's outer cut line into the bleed. Inside the outer outline (vinyl and
 * openings alike) the pixels stay as they are: a transparent overlay, like baked decals, must not
 * grow, and the surface mesh already reaches past every opening's cut.
 */
export function bleedFill(kit, cv, pxPerMm) {
  const grown = canvas(cv.width, cv.height), g = grown.getContext("2d");
  g.drawImage(cv, 0, 0);
  dilate(grown, Math.ceil(3 * pxPerMm));
  g.save();
  g.setTransform(sheetMatrix(cv, pxPerMm));
  g.globalCompositeOperation = "destination-out";
  g.fillStyle = "#fff";
  for (const p of kit.pieces) { pathOf(g, p.cut.slice(0, 1)); g.fill(); } // outer outlines only
  g.restore();
  g.globalCompositeOperation = "source-over";
  g.drawImage(cv, 0, 0);
  return grown;
}

/** Keep only the bleed areas of a full-sheet canvas. */
export function clipToBleed(kit, cv, pxPerMm) {
  const g = cv.getContext("2d");
  g.save();
  g.setTransform(sheetMatrix(cv, pxPerMm));
  g.globalCompositeOperation = "destination-in";
  g.fillStyle = "#fff";
  pathOf(g, kit.pieces.map((p) => p.bleed[0]));
  g.fill();
  g.restore();
  return cv;
}

// ------------------------------------------------------------------ look bake (GPU)
/**
 * Bake a look onto the kit: `look` is a design id (designs.js DESIGNS) or a spec (e.g.
 * Controller3D.look().spec). labels, steamLogo: designs.js apply options; decals: a decals.js engine whose
 * decals are drawn too (the 3D view's). `glow` 0..1 adds the design's neon and decal glow.
 */
export async function bakeLook(kit, look, pxPerMm, { glow = 0.5, labels = null, steamLogo = true, decals = null, decalsOnly = false } = {}) {
  // decalsOnly: just the decals, on a transparent sheet (printed over an uploaded picture). The
  // look underneath is plain black, so the shaded colour is the decal colour already multiplied
  // by its cover (premultiplied alpha), and the cover is the alpha.
  if (decalsOnly) {
    look = customSpec(Object.fromEntries(PARTS.map((n) => [n, { color: "#000000", finish: "matte" }])), "decals");
    steamLogo = false; // nothing but the decals
  }
  const root = await loadModel();
  const [W, H] = kit.size_mm;
  const { cv: out, g: og } = kitCanvas(kit, pxPerMm), { width, height } = out;
  // Rendered in tiles of at most TILE px: one big render fails on some GPUs and drivers.
  const TILE = 2048, tw = Math.min(TILE, width), th = Math.min(TILE, height);
  const renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true, preserveDrawingBuffer: true });
  renderer.setPixelRatio(1);
  renderer.setSize(tw, th, false);
  renderer.outputColorSpace = THREE.SRGBColorSpace;
  renderer.setClearColor(0x000000, 0);
  const scene = new THREE.Scene();
  const camera = new THREE.PerspectiveCamera(30, W / H, 0.01, 5);
  camera.position.set(0, 0, 0.5); camera.lookAt(0, 0, 0); // a front view, for the design's view-dependent glow
  const bkOrigin = { value: new THREE.Vector2(0, 0) }, bkSize = { value: new THREE.Vector2(W, H) }, bkGlow = { value: glow };
  const meshes = [];
  for (const p of kit.pieces) {
    const g = new THREE.BufferGeometry();
    g.setAttribute("position", new THREE.Float32BufferAttribute(p.pos, 3));
    g.setAttribute("bkUv", new THREE.Float32BufferAttribute(p.uv, 2));
    g.setAttribute("uv", new THREE.Float32BufferAttribute(p.uv0 ?? new Float32Array((p.pos.length / 3) * 2), 2));
    if (p.cap) g.setAttribute("_cap", new THREE.Float32BufferAttribute(p.cap, 1));
    g.setIndex(p.faces);
    g.computeVertexNormals();
    const mat = new THREE.MeshPhysicalMaterial({ side: THREE.DoubleSide });
    installDesignShader(THREE, mat, g);
    const prev = mat.onBeforeCompile, prevKey = mat.customProgramCacheKey;
    mat.onBeforeCompile = function (sh, r) {
      prev?.call(this, sh, r);
      sh.uniforms.bkSize = bkSize; sh.uniforms.bkOrigin = bkOrigin; sh.uniforms.bkGlow = bkGlow;
      sh.vertexShader = "attribute vec2 bkUv;\nuniform vec2 bkSize, bkOrigin;\n" + sh.vertexShader.replace("#include <project_vertex>",
        "#include <project_vertex>\ngl_Position = vec4((bkUv - bkOrigin) / bkSize * 2.0 - 1.0, 0.0, 1.0); // draw on the flat sheet (this tile)");
      // print colour, no lighting (decals only: premultiplied by their cover)
      sh.fragmentShader = "uniform float bkGlow;\n" + sh.fragmentShader.replace("#include <tonemapping_fragment>",
        `gl_FragColor = vec4(clamp(diffuseColor.rgb + totalEmissiveRadiance * bkGlow, 0.0, 1.0), ${decalsOnly ? "clamp(dcCover, 0.0, 1.0)" : "1.0"});`);
    };
    mat.customProgramCacheKey = function () { return String(prevKey?.call(this) ?? "") + (decalsOnly ? "|bake-decals" : "|bake"); };
    const mesh = new THREE.Mesh(g, mat);
    mesh.frustumCulled = false;
    scene.add(mesh);
    meshes.push({ mesh, part: p.part });
  }
  // Decals: the kit's surface is in model space already, so each piece maps 1:1 (identity).
  for (const { mesh, part } of decals ? meshes : []) decals.bind(mesh, part);
  const L = () => new THREE.DirectionalLight();
  const designs = createDesigns(THREE, { root, renderer, scene, meshes, sockets: [], inside: null, lights: { key: L(), rim: L(), fill: L(), kick: L(), hemi: new THREE.HemisphereLight() } });
  designs.apply(typeof look === "string" ? await designs.load(look) : look, { labels, steamLogo });
  await designs.ready(); // image-tile patterns load in the background
  for (let y = 0; y < height; y += th) for (let x = 0; x < width; x += tw) {
    // this tile, canvas px (y down) -> kit mm (y up)
    bkOrigin.value.set(x / pxPerMm, (height - y - th) / pxPerMm);
    bkSize.value.set(tw / pxPerMm, th / pxPerMm);
    withDesignRootIdentity(() => renderer.render(scene, camera));
    og.drawImage(renderer.domElement, x, y);
    await new Promise((r) => setTimeout(r)); // stay responsive between tiles
  }
  renderer.dispose();
  renderer.forceContextLoss(); // dispose() alone leaves the GL context alive until the page dies
  releaseSharedTextures();
  for (const { mesh } of meshes) { decals?.unbind(mesh); mesh.geometry.dispose(); mesh.material.dispose(); }
  // the meshes stop at the wrap limit; carry the art into the bleed
  return clipToBleed(kit, decalsOnly ? bleedFill(kit, out, pxPerMm) : dilate(out, Math.ceil(4 * pxPerMm)), pxPerMm);
}

// ------------------------------------------------------------------ export
/**
 * SVG unit variants of the cut file. Every variant has absolute coordinates (no transforms), a
 * width/height with the unit and a viewBox of the same size in user units:
 *   mm     1 unit = 1 mm (Inkscape, Illustrator, CorelDRAW, LightBurn, sign-shop RIPs)
 *   72dpi  1 unit = 1 px at 72 px/in (Silhouette Studio Designer Edition: "SVGs must be 72 DPI";
 *          Cricut Design Space if the mm file comes in the wrong size)
 *   96dpi  1 unit = 1 px at 96 px/in (tools that assume CSS px)
 * Check the result against the kit width (kit.size_mm[0]) after import either way.
 */
export const SVG_UNITS = { mm: [1, "mm"], "72dpi": [72 / 25.4, "px"], "96dpi": [96 / 25.4, "px"] };
/** A ring without its repeated closing point (the SVG and DXF writers close it themselves). */
const openRing = (r) => (r.length > 1 && r[0][0] === r.at(-1)[0] && r[0][1] === r.at(-1)[1] ? r.slice(0, -1) : r);
const ringsPath = (rings, H, s = 1) => rings.map((r) =>
  "M" + openRing(r).map(([x, y]) => `${(x * s).toFixed(4)},${((H - y) * s).toFixed(4)}`).join(" L") + " Z").join(" ");
const svgHead = (W, H, s, unit, title, desc) =>
  `<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:inkscape="http://www.inkscape.org/namespaces/inkscape" version="1.1" width="${(W * s).toFixed(3)}${unit}" height="${(H * s).toFixed(3)}${unit}" viewBox="0 0 ${(W * s).toFixed(3)} ${(H * s).toFixed(3)}">
<title>${title}</title>
<desc>${desc} Outline from Valve's Steam Controller CAD (CC BY-NC-SA 4.0). Unofficial; not affiliated with Valve.</desc>`;

/**
 * Cut file (SVG): one path per piece (outer edge + openings, evenodd) on the CutContour layer,
 * hairline magenta stroke, no fill. `artDataUrl` (a data: URI, so the file is self-contained)
 * adds the art underneath for print & cut; `units` is a key of SVG_UNITS.
 */
export function cutSvg(kit, artDataUrl = null, { units = "mm" } = {}) {
  const [W, H] = kit.size_mm;
  const [s, unit] = SVG_UNITS[units] ?? SVG_UNITS.mm;
  const desc = `1:1 cut file, ${W.toFixed(3)} x ${H.toFixed(3)} mm` + (kit.clearance != null ? `, openings ${kit.clearance} mm clear of the controller's edges.` : ".")
    + " Fit not tested on a physical controller."
    + (units === "mm" ? " 1 user unit = 1 mm." : ` 1 user unit = 1 px at ${units.slice(0, 2)} px per inch.`);
  const paths = kit.pieces.map((p) => `<path id="cut-${p.name}" d="${ringsPath(p.cut, H, s)}"/>`).join("\n");
  return `${svgHead(W, H, s, unit, "Steam Controller skin kit", desc)}
${artDataUrl ? `<g id="Print" inkscape:groupmode="layer" inkscape:label="Print"><image x="0" y="0" width="${(W * s).toFixed(3)}" height="${(H * s).toFixed(3)}" preserveAspectRatio="none" xlink:href="${artDataUrl}" href="${artDataUrl}"/></g>\n` : ""}<g id="CutContour" inkscape:groupmode="layer" inkscape:label="CutContour" fill="none" stroke="#ec008c" stroke-width="${(0.1 * s).toFixed(4)}" fill-rule="evenodd">
${paths}
</g>
</svg>
`;
}

/** Cut file (DXF R12 / AC1009, millimetres: $INSUNITS 4, $MEASUREMENT 1), closed POLYLINEs on layer CUT. */
export function cutDxf(kit) {
  const pts = kit.pieces.flatMap((p) => p.cut.flat());
  const xs = pts.map((p) => p[0]), ys = pts.map((p) => p[1]);
  const f = (v) => v.toFixed(4);
  const out = ["0", "SECTION", "2", "HEADER", "9", "$ACADVER", "1", "AC1009", "9", "$INSUNITS", "70", "4", "9", "$MEASUREMENT", "70", "1",
    "9", "$EXTMIN", "10", f(Math.min(...xs)), "20", f(Math.min(...ys)), "30", "0.0", "9", "$EXTMAX", "10", f(Math.max(...xs)), "20", f(Math.max(...ys)), "30", "0.0", "0", "ENDSEC",
    "0", "SECTION", "2", "TABLES", "0", "TABLE", "2", "LTYPE", "70", "1",
    "0", "LTYPE", "2", "CONTINUOUS", "70", "0", "3", "Solid line", "72", "65", "73", "0", "40", "0.0", "0", "ENDTAB",
    "0", "TABLE", "2", "LAYER", "70", "1", "0", "LAYER", "2", "CUT", "70", "0", "62", "6", "6", "CONTINUOUS", "0", "ENDTAB", "0", "ENDSEC",
    "0", "SECTION", "2", "ENTITIES"];
  for (const p of kit.pieces) for (const ring of p.cut) {
    out.push("0", "POLYLINE", "8", "CUT", "66", "1", "10", "0.0", "20", "0.0", "30", "0.0", "70", "1");
    for (const [x, y] of openRing(ring)) out.push("0", "VERTEX", "8", "CUT", "10", f(x), "20", f(y), "30", "0.0");
    out.push("0", "SEQEND", "8", "CUT");
  }
  out.push("0", "ENDSEC", "0", "EOF");
  return out.join("\r\n") + "\r\n";
}

/**
 * 1:1 paper test (SVG, mm): the kit's cut lines with a 50 mm bar and a 25.4 mm (1 in) square
 * below them. Print at 100% / Actual size and measure both before cutting vinyl.
 */
export function testPrintSvg(kit) {
  const [KW, KH] = kit.size_mm;
  const W = Math.max(KW + 20, 200), H = KH + 60, ox = (W - KW) / 2, oy = 10;
  // kit mm (y up) -> page: x + ox, and y measured down from the page top with the kit oy below it
  const paths = kit.pieces.map((p) => `<path d="${ringsPath(p.cut.map((r) => r.map(([x, y]) => [x + ox, y - oy])), KH, 1)}"/>`).join("\n");
  const bx = 10, by = oy + KH + 22;
  const ticks = Array.from({ length: 51 }, (_, i) => `<line x1="${bx + i}" y1="${by + 3}" x2="${bx + i}" y2="${by + 3 + (i % 10 ? (i % 5 ? 3 : 4.5) : 6)}"/>`).join("");
  return `${svgHead(W, H, 1, "mm", "Steam Controller skin kit - 1:1 test print", `Paper test page, ${W.toFixed(1)} x ${H.toFixed(1)} mm.`)}
<g id="CutContour" fill="none" stroke="#ec008c" stroke-width="0.1" fill-rule="evenodd">
${paths}
</g>
<g id="Calibration" fill="none" stroke="#000" stroke-width="0.1"><rect x="${bx}" y="${by}" width="50" height="3"/>${ticks}<rect x="${bx + 62}" y="${by - 12}" width="25.4" height="25.4"/></g>
<g font-family="Arial, Helvetica, sans-serif" font-size="2.8" fill="#000">
<text x="${bx}" y="${by - 1.5}">50 mm</text><text x="${bx + 62}" y="${by - 13.5}">25.4 mm = 1 in</text>
<text x="${bx + 95}" y="${by - 8}">Print at 100% / Actual size (never "fit to page").</text>
<text x="${bx + 95}" y="${by - 4}">The bar must measure 50.0 mm, the square 25.4 mm.</text>
<text x="${bx + 95}" y="${by}">Kit ${KW.toFixed(1)} x ${KH.toFixed(1)} mm${kit.clearance != null ? `, openings ${kit.clearance} mm clear` : ""}.</text>
<text x="${bx + 95}" y="${by + 4}">Cut it out with a craft knife and lay it on the controller.</text>
<text x="${bx + 95}" y="${by + 8}">UNTESTED FIT: check this paper before cutting vinyl.</text>
</g>
</svg>
`;
}

/** PNG of a canvas with its resolution written into the file (pHYs), so print software sizes it 1:1. */
export async function pngWithDpi(cv, dpi) {
  const blob = await new Promise((r) => cv.toBlob(r, "image/png"));
  const buf = new Uint8Array(await blob.arrayBuffer());
  const ppm = Math.round(dpi / 0.0254);
  const chunk = new Uint8Array(21);
  const dv = new DataView(chunk.buffer);
  dv.setUint32(0, 9); chunk.set([0x70, 0x48, 0x59, 0x73], 4); dv.setUint32(8, ppm); dv.setUint32(12, ppm); chunk[16] = 1;
  dv.setUint32(17, crc32(chunk.subarray(4, 17)));
  // insert after IHDR (8-byte signature + 25-byte IHDR chunk)
  const out = new Uint8Array(buf.length + 21);
  out.set(buf.subarray(0, 33)); out.set(chunk, 33); out.set(buf.subarray(33), 54);
  return out;
}
let crcTable = null;
function crc32(bytes) {
  crcTable ??= Array.from({ length: 256 }, (_, n) => { let c = n; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; return c >>> 0; });
  let c = 0xffffffff;
  for (const b of bytes) c = crcTable[(c ^ b) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}
export function toBase64(bytes) {
  let s = "";
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
  return btoa(s);
}

/**
 * Print-shop PDF, two pages:
 *  1. the kit at true size (mm -> pt): the art as a JPEG (white where there is no art, so no
 *     ink), plus the cut lines as vector paths in the spot colour "CutContour" (100% magenta
 *     alternate, overprint on). That's what print-and-cut RIPs (VersaWorks, Flexi, Onyx,
 *     Silhouette) look for.
 *  2. a spec sheet: sizes, material, laminate, cutting and licence notes.
 * `spec` is a list of [label, value] lines for page 2.
 */
export async function printPdf(kit, cv, dpi, spec = []) {
  const flat = canvas(cv.width, cv.height), fg = flat.getContext("2d");
  fg.fillStyle = "#fff"; fg.fillRect(0, 0, flat.width, flat.height); fg.drawImage(cv, 0, 0);
  const jpg = new Uint8Array(await (await new Promise((r) => flat.toBlob(r, "image/jpeg", 0.95))).arrayBuffer());
  const [W, H] = kit.size_mm, k = 72 / 25.4, pw = W * k, ph = H * k;
  const n = (v) => (Math.round(v * 1000) / 1000).toString();
  const ascii = (s) => String(s).replace(/[×]/g, "x").replace(/[·•–—]/g, "-").replace(/[^\x20-\x7e]/g, "");
  const esc = (s) => ascii(s).replace(/[\()]/g, (c) => "\\" + c);

  let page1 = `q ${n(pw)} 0 0 ${n(ph)} 0 0 cm /Im1 Do Q\n/GS1 gs /CS1 CS 1 SCN 0.25 w 1 J 1 j\n`;
  for (const p of kit.pieces) for (const ring of p.cut) {
    ring.forEach(([x, y], i) => { page1 += `${n(x * k)} ${n(y * k)} ${i ? "l" : "m"}\n`; });
    page1 += "h S\n";
  }
  let page2 = "BT /F2 16 Tf 56 785 Td (Steam Controller skin kit: print and cut) Tj ET\n";
  let y = 755;
  for (const [label, value] of spec) {
    const v = ascii(value);
    page2 += `BT /F2 10 Tf 56 ${y} Td (${esc(label)}) Tj ET\n`;
    // wrap the value at ~70 characters
    const words = v.split(" "); let line = "";
    for (const w of words) {
      if ((line + " " + w).trim().length > 70) { page2 += `BT /F1 10 Tf 200 ${y} Td (${esc(line.trim())}) Tj ET\n`; y -= 14; line = ""; }
      line += " " + w;
    }
    page2 += `BT /F1 10 Tf 200 ${y} Td (${esc(line.trim())}) Tj ET\n`;
    y -= 22;
  }
  page2 += `BT /F1 8 Tf 56 40 Td (${esc("Unofficial fan-made tool, not affiliated with Valve. Steam is a trademark of Valve Corporation.")}) Tj ET\n`;

  const enc = new TextEncoder();
  const parts = [], offsets = [];
  let length = 0;
  const push = (x) => { const b = typeof x === "string" ? enc.encode(x) : x; parts.push(b); length += b.length; };
  const obj = (id, body) => { offsets[id] = length; push(`${id} 0 obj\n`); for (const b of [].concat(body)) push(b); push("\nendobj\n"); };
  const stream = (dict, data) => { const b = typeof data === "string" ? enc.encode(data) : data; return [`<< ${dict} /Length ${b.length} >>\nstream\n`, b, "\nendstream"]; };

  push("%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
  obj(1, "<< /Type /Catalog /Pages 2 0 R >>");
  obj(2, "<< /Type /Pages /Kids [3 0 R 8 0 R] /Count 2 >>");
  obj(3, `<< /Type /Page /Parent 2 0 R /MediaBox [0 0 ${n(pw)} ${n(ph)}] /TrimBox [0 0 ${n(pw)} ${n(ph)}] ` +
    "/Resources << /XObject << /Im1 5 0 R >> /ColorSpace << /CS1 6 0 R >> /ExtGState << /GS1 7 0 R >> >> /Contents 4 0 R >>");
  obj(4, stream("", page1));
  obj(5, stream(`/Type /XObject /Subtype /Image /Width ${flat.width} /Height ${flat.height} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode`, jpg));
  obj(6, "[/Separation /CutContour /DeviceCMYK << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 1 0 0] /N 1 >>]");
  obj(7, "<< /Type /ExtGState /OP true /op true /OPM 1 >>");
  obj(8, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595.28 841.89] /Resources << /Font << /F1 9 0 R /F2 10 0 R >> >> /Contents 11 0 R >>");
  obj(9, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>");
  obj(10, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>");
  obj(11, stream("", page2));
  obj(12, `<< /Title (Steam Controller skin kit) /Producer (Steam Controller Studio Skin Maker) /Subject (${dpi} dpi art, CutContour spot colour) >>`);
  const xref = length;
  let x = "xref\n0 13\n0000000000 65535 f \n";
  for (let i = 1; i <= 12; i++) x += String(offsets[i]).padStart(10, "0") + " 00000 n \n";
  push(x + `trailer\n<< /Size 13 /Root 1 0 R /Info 12 0 R >>\nstartxref\n${xref}\n%%EOF\n`);
  const out = new Uint8Array(length);
  let o = 0;
  for (const b of parts) { out.set(b, o); o += b.length; }
  return out;
}
