// Decal engine: projected pictures and text anywhere on the 3D controller.
//
// A decal is a box projector in model space: centre, surface normal, turn, width and height in
// metres (model units) and a depth. Each pixel's model-space point is moved into the box; inside it,
// the decal's picture is sampled, faded where the surface turns away. No UVs are needed, so a
// decal can cover the shell and the buttons and run across their seams.
//
// Every mesh keeps a fixed object -> model matrix from its rest pose, so a decal moves with a
// pressed button or a tilted stick. Pictures live in one DataArrayTexture (up to MAX layers of
// SIZE², grown as pictures are added). The shader patch draws at designs.js's //@@DECALS marker:
// after the design, before the highlight. Button labels and design motifs are designs.js's.
//
// API: installDecalShader(THREE, material) once per material (after installDesignShader), then
// createDecals(THREE, { root, meshes: [{ mesh, part }], onChange }) ->
//   max, list(), get(id), add(spec) -> Promise<id>, addOnPart(part, spec, place) -> Promise<id>,
//   update(id, patch), place(id, pointWorld, normalWorld, part), reorder(id, step), remove(id),
//   toJSON(), fromJSON(array) -> Promise,
//   bind(mesh, part, toModel) / unbind(mesh): draw the same decals on another mesh (Skin Maker bake).
// Editing (controller3d.js's direct manipulation):
//   locate(id, pointWorld) -> {x, y, z} in the decal's box (inside: |x|,|y| <= 0.5, |z| <= 1),
//   pickAt(pointWorld, part, margin) -> topmost decal id under a surface point, or null,
//   outline(id) -> world-space { centre, corners [TL, TR, BR, BL], top, normal, u, v, width, height },
//   normalAt(hit) -> smooth world normal of a raycast hit (vertex normals, barycentric),
//   surface(pointModel, normalModel) -> { position, normal, part } re-dropped onto the controller,
//   duplicate(id, patch) -> Promise<id>, mirror(id, { flip }) -> Promise<id> (twin part / x = 0),
//   nudge(id, dxMm, dyMm, axes) along the decal's own axes, centre(id) snaps to its part's centre,
//   partCentre(part, facing) -> { position, normal } in model space.
import { patchShader } from "./designs.js";

const MAX = 8;     // decals (one picture layer each)
const SIZE = 1024; // px, side of a picture layer
/** Saved pictures are scaled down to this (keeps skin.json well under its 8 MB limit). */
const SAVE_SIZE = 768;

let shared = null; // uniforms shared by every patched material
/** The pictures' texture array (null until a material is patched); the 3D view disposes it when it releases the GPU. */
export const decalTexture = () => shared?.dcTex.value ?? null;
/**
 * The pictures' texture array: SIZE² x `depth` layers, or one blank 1x1 layer while there are no
 * pictures (a full array is 32 MB here and ~43 MB on the GPU with mipmaps; most controllers have none).
 */
function pictureArray(THREE, depth) {
  const s = depth ? SIZE : 1;
  const tex = new THREE.DataArrayTexture(new Uint8Array(s * s * 4 * Math.max(1, depth)), s, s, Math.max(1, depth));
  tex.colorSpace = THREE.SRGBColorSpace;
  tex.minFilter = THREE.LinearMipmapLinearFilter;
  tex.magFilter = THREE.LinearFilter;
  tex.generateMipmaps = true;
  tex.anisotropy = 8;
  tex.needsUpdate = true;
  return tex;
}
/**
 * Make room for `depth` picture layers (0 = none: back to the blank 1x1), keeping the pictures in
 * the layers that stay. A new array replaces the old one (GPU storage is fixed-size); the shared
 * uniform carries it to every material.
 */
function fitLayers(THREE, depth) {
  const old = shared.dcTex.value, has = old.image.width === SIZE ? old.image.depth : 0;
  if (depth === has) return old;
  const tex = pictureArray(THREE, depth);
  if (has && depth) tex.image.data.set(old.image.data.subarray(0, Math.min(has, depth) * SIZE * SIZE * 4));
  old.dispose();
  shared.dcTex.value = tex;
  return tex;
}
function sharedUniforms(THREE) {
  if (shared) return shared;
  shared = {
    dcN: { value: 0 },
    dcM: { value: Array.from({ length: MAX }, () => new THREE.Matrix4()) },
    dcS: { value: Array.from({ length: MAX }, () => new THREE.Vector3(0, 0, 1)) }, // surface normal (out)
    dcO: { value: Array.from({ length: MAX }, () => new THREE.Vector4()) },        // opacity, fade start (cos), glow, layer
    dcT: { value: Array.from({ length: MAX }, () => new THREE.Color(1, 1, 1)) },  // tint
    dcTex: { value: pictureArray(THREE, 0) },
  };
  return shared;
}

const VERT_HEAD = `varying vec3 vDcP; varying vec3 vDcN; uniform mat4 dcMesh;\n`;
const VERT_BODY = `vDcP = (dcMesh * vec4(transformed, 1.0)).xyz; vDcN = mat3(dcMesh) * objectNormal;\n`;
const FRAG_HEAD = `varying vec3 vDcP; varying vec3 vDcN;
uniform int dcN; uniform mat4 dcM[${MAX}]; uniform vec3 dcS[${MAX}]; uniform vec4 dcO[${MAX}]; uniform vec3 dcT[${MAX}];
uniform float dcPart[${MAX}]; uniform highp sampler2DArray dcTex;
`;
const FRAG_COLOR = `vec3 dcGlow = vec3(0.0); float dcCover = 0.0;
{
  vec3 dn = normalize(vDcN);
  for (int i = 0; i < ${MAX}; i++) {
    if (i >= dcN) break;
    if (dcPart[i] < 0.5) continue;
    vec3 q = (dcM[i] * vec4(vDcP, 1.0)).xyz;
    if (abs(q.x) > 0.5 || abs(q.y) > 0.5 || abs(q.z) > 1.0) continue;
    float facing = dot(dn, dcS[i]);
    float f = smoothstep(dcO[i].y, dcO[i].y + 0.25, facing);
    if (f <= 0.0) continue;
    vec4 t = texture(dcTex, vec3(q.x + 0.5, 0.5 - q.y, dcO[i].w));
    float a = t.a * dcO[i].x * f;
    vec3 c = t.rgb * dcT[i];
    diffuseColor.rgb = mix(diffuseColor.rgb, c, a);
    dcCover = max(dcCover, a);
    dcGlow += c * a * dcO[i].z;
  }
}
`;

/** Patch a material (call after installDesignShader). Per-material: dcMesh and dcPart. */
export function installDecalShader(THREE, mat) {
  const s = sharedUniforms(THREE);
  const own = { dcMesh: { value: new THREE.Matrix4() }, dcPart: { value: new Array(MAX).fill(0) } };
  patchShader(mat, "|decals", (sh) => {
    if (!sh.fragmentShader.includes("//@@DECALS")) { console.warn("decals.js: no //@@DECALS marker (is designs.js installed first?)"); return; }
    Object.assign(sh.uniforms, s, own);
    sh.vertexShader = VERT_HEAD + sh.vertexShader.replace("#include <worldpos_vertex>", "#include <worldpos_vertex>\n" + VERT_BODY);
    sh.fragmentShader = FRAG_HEAD + sh.fragmentShader
      .replace("//@@DECALS", FRAG_COLOR)
      .replace("#include <emissivemap_fragment>", "#include <emissivemap_fragment>\ntotalEmissiveRadiance += dcGlow;")
      // A decal is printed vinyl: not metal, satin, whatever the part underneath is made of.
      .replace("#include <metalnessmap_fragment>", "#include <metalnessmap_fragment>\nmetalnessFactor = mix(metalnessFactor, 0.0, dcCover);")
      .replace("#include <roughnessmap_fragment>", "#include <roughnessmap_fragment>\nroughnessFactor = mix(roughnessFactor, 0.45, dcCover);");
  });
  return (mat.userData.decal = own);
}

// ------------------------------------------------------------------ pictures
function loadImage(src) {
  return new Promise((ok, bad) => {
    const img = new Image();
    img.onload = () => ok(img);
    img.onerror = () => bad(new Error("couldn't read that picture"));
    img.src = src;
  });
}
/** Text drawn on a transparent canvas; returns { canvas, aspect }. */
function textCanvas({ text, color = "#ffffff", font = "'Segoe UI', Arial, sans-serif", weight = 800, outline = "", halo = "" }) {
  const probe = document.createElement("canvas").getContext("2d");
  const px = 200;
  probe.font = `${weight} ${px}px ${font}`;
  const w = Math.max(1, probe.measureText(text).width), pad = px * 0.25;
  const cv = document.createElement("canvas");
  cv.width = Math.ceil(w + pad * 2); cv.height = Math.ceil(px * 1.3 + pad);
  const g = cv.getContext("2d");
  g.font = `${weight} ${px}px ${font}`; g.textAlign = "center"; g.textBaseline = "middle";
  if (halo) { g.shadowColor = halo; g.shadowBlur = px * 0.15; }
  if (outline) { g.lineWidth = px * 0.08; g.strokeStyle = outline; g.lineJoin = "round"; g.strokeText(text, cv.width / 2, cv.height / 2); }
  g.fillStyle = color; g.fillText(text, cv.width / 2, cv.height / 2);
  return { canvas: cv, aspect: cv.width / cv.height };
}
function scaledDataUrl(source, max) {
  const w = source.naturalWidth ?? source.width, h = source.naturalHeight ?? source.height;
  const k = Math.min(1, max / Math.max(w, h));
  const cv = document.createElement("canvas");
  cv.width = Math.max(1, Math.round(w * k)); cv.height = Math.max(1, Math.round(h * k));
  cv.getContext("2d").drawImage(source, 0, 0, cv.width, cv.height);
  return cv.toDataURL("image/png");
}

// ------------------------------------------------------------------ engine
export function createDecals(THREE, { root, meshes, onChange }) {
  const s = sharedUniforms(THREE);
  root.updateMatrixWorld(true);
  const rootInv = root.matrixWorld.clone().invert();
  const targets = meshes.filter(({ mesh }) => mesh.material?.userData?.decal); // grows with bind()
  for (const { mesh } of targets) mesh.material.userData.decal.dcMesh.value.copy(rootInv).multiply(mesh.matrixWorld); // rest pose
  const surfaces = targets.map((t) => t.mesh); // the controller's own meshes (not bake meshes), for re-dropping
  // World <-> model now: the root turns when the 3D view follows the real controller.
  const modelToWorld = () => { root.updateMatrixWorld(true); return root.matrixWorld; };
  const worldToModel = () => modelToWorld().clone().invert();

  const decals = []; // ordered, bottom first
  const byId = (id) => decals.find((d) => d.id === id);
  let nextId = 1;
  let sg = null; // SIZE² scratch canvas, made with the first picture

  function freeLayer() {
    for (let l = 0; l < MAX; l++) if (!decals.some((d) => d.layer === l)) return l;
    throw new Error(`at most ${MAX} decals`);
  }
  function upload(d) {
    if (!sg) {
      const scratch = document.createElement("canvas");
      scratch.width = scratch.height = SIZE;
      sg = scratch.getContext("2d", { willReadFrequently: true });
    }
    const tex = s.dcTex.value.image.width === SIZE && s.dcTex.value.image.depth > d.layer ? s.dcTex.value : fitLayers(THREE, d.layer + 1);
    sg.clearRect(0, 0, SIZE, SIZE);
    sg.drawImage(d.source, 0, 0, SIZE, SIZE); // stretched; the decal's height keeps the aspect
    const px = sg.getImageData(0, 0, SIZE, SIZE).data;
    tex.image.data.set(px, d.layer * SIZE * SIZE * 4);
    tex.needsUpdate = true;
  }
  /** After removals: keep only the layers up to the highest one in use (none: the blank 1x1). */
  const shrink = () => fitLayers(THREE, decals.reduce((n, d) => Math.max(n, d.layer + 1), 0));
  const changed = () => { sync(); try { onChange?.(); } catch (e) { console.error(e); } };

  /** The decal's own axes in model space: u (picture right), v (picture up), n (out), w/h (m). */
  function axesOf(d) {
    const n = new THREE.Vector3().fromArray(d.normal).normalize();
    const up = Math.abs(n.y) > 0.9 ? new THREE.Vector3(0, 0, -1) : new THREE.Vector3(0, 1, 0); // top surfaces: "up" points to the back
    const V0 = up.addScaledVector(n, -up.dot(n)).normalize(), U0 = new THREE.Vector3().crossVectors(V0, n);
    const c = Math.cos(d.rotate * Math.PI / 180), sn = Math.sin(d.rotate * Math.PI / 180);
    return { n, u: U0.clone().multiplyScalar(c).addScaledVector(V0, sn), v: V0.clone().multiplyScalar(c).addScaledVector(U0, -sn), w: d.width, h: d.width / d.aspect };
  }
  /** Box projector for one decal (model space): rows u/w, v/h, -n/depth. */
  function matrixFor(d, out) {
    const { n, u, v, w, h } = axesOf(d), depth = Math.max(w, h) * 0.6 + 0.002;
    const p = new THREE.Vector3().fromArray(d.position);
    const r0 = u.divideScalar(d.flipX ? -w : w), r1 = v.divideScalar(h), r2 = n.negate().divideScalar(depth);
    return out.set(r0.x, r0.y, r0.z, -r0.dot(p), r1.x, r1.y, r1.z, -r1.dot(p), r2.x, r2.y, r2.z, -r2.dot(p), 0, 0, 0, 1);
  }
  const ray = new THREE.Raycaster();
  /** Drop a model-space point onto the controller along -normal: { position, normal, part } (model space) or null. */
  function surface(p, n, reach = 0.012) {
    const W = modelToWorld(), Winv = worldToModel();
    const P = new THREE.Vector3().fromArray(p), N = new THREE.Vector3().fromArray(n).normalize();
    ray.set(P.clone().addScaledVector(N, reach).applyMatrix4(W), N.clone().negate().transformDirection(W));
    ray.near = 0; ray.far = reach * 2.5;
    const hit = ray.intersectObjects(surfaces, false)[0];
    if (!hit) return null;
    return { position: hit.point.applyMatrix4(Winv).toArray(), normal: normalAt(THREE, hit).transformDirection(Winv).toArray(), part: hit.object.name };
  }
  const meshOf = (part) => targets.find((t) => t.part === part && surfaces.includes(t.mesh))?.mesh;

  function sync() {
    const placed = decals.filter((d) => d.position && d.visible !== false);
    s.dcN.value = placed.length;
    placed.forEach((d, i) => {
      matrixFor(d, s.dcM.value[i]);
      s.dcS.value[i].fromArray(d.normal).normalize();
      s.dcO.value[i].set(d.opacity, Math.cos(d.maxAngle * Math.PI / 180), d.glow, d.layer);
      s.dcT.value[i].set(d.tint);
      for (const { mesh, part } of targets) mesh.material.userData.decal.dcPart.value[i] = !d.only || d.only === part ? 1 : 0;
    });
  }

  const DEFAULTS = { name: "Decal", width: 0.02, rotate: 0, opacity: 1, tint: "#ffffff", glow: 0, maxAngle: 75, only: null, position: null, normal: [0, 0, 1], visible: true, flipX: false };
  const pub = ({ source, layer, ...rest }) => rest;

  return {
    max: MAX,
    list() { return decals.map(pub); },
    get(id) { const d = byId(id); return d ? pub(d) : null; },
    /**
     * Add a decal (not yet placed unless spec.position is given).
     * spec: { src } picture (data/blob URL or File) or { text, color, font, weight, outline, halo },
     * plus any of DEFAULTS. Returns its id.
     */
    async add(spec) {
      const layer = freeLayer();
      let source, aspect, saved;
      if (spec.text != null) {
        ({ canvas: source, aspect } = textCanvas(spec));
        saved = { text: spec.text, color: spec.color, font: spec.font, weight: spec.weight, outline: spec.outline, halo: spec.halo };
      } else {
        const url = spec.src instanceof Blob ? URL.createObjectURL(spec.src) : spec.src;
        try { source = await loadImage(url); } finally { if (spec.src instanceof Blob) URL.revokeObjectURL(url); }
        aspect = source.naturalWidth / source.naturalHeight;
        saved = { src: typeof spec.src === "string" && spec.src.startsWith("data:") && spec.src.length < 1.5e6 ? spec.src : scaledDataUrl(source, SAVE_SIZE) };
      }
      const pick = Object.fromEntries(Object.keys(DEFAULTS).map((k) => [k, spec[k] ?? DEFAULTS[k]]));
      if (spec.fit) pick.width = spec.fit * Math.min(1, aspect); // fit inside a fit x fit square
      const d = { ...pick, id: nextId++, layer, aspect, source, content: saved, preview: scaledDataUrl(source, 96) };
      if (spec.text != null && !spec.name) d.name = `“${spec.text}”`;
      decals.push(d);
      upload(d);
      changed();
      return d.id;
    },
    /**
     * A picture on a part's top face: place = { scale, rotate, offsetX, offsetY, opacity }, offsets
     * in units of the top's longer side, rotate clockwise. Only drawn on that part. (Version 1 skins
     * saved their per-part pictures this way.)
     */
    async addOnPart(part, spec, place = {}) {
      const t = targets.find((x) => x.part === part);
      if (!t) throw new Error(`no part ${part}`);
      const f = topFrame(THREE, t.mesh, root, place);
      const id = await this.add({ ...spec, position: f.position, normal: f.normal, fit: f.side * Math.max(0.05, place.scale ?? 1),
        rotate: -(place.rotate ?? 0), opacity: place.opacity ?? 1, only: part, maxAngle: 60 });
      byId(id).part = part;
      return id;
    },
    /** Draw the decals on another mesh too; toModel maps its geometry into model space (default identity). */
    bind(mesh, part, toModel = null) {
      installDecalShader(THREE, mesh.material);
      if (toModel) mesh.material.userData.decal.dcMesh.value.copy(toModel);
      targets.push({ mesh, part });
      sync();
    },
    unbind(mesh) {
      const i = targets.findIndex((t) => t.mesh === mesh);
      if (i >= 0) targets.splice(i, 1);
    },
    /** Change settings: width (m), rotate (deg), opacity, tint, glow, maxAngle, only (part or null), visible, name. */
    update(id, patch) {
      const d = byId(id);
      if (!d) return;
      for (const k of ["width", "rotate", "opacity", "tint", "glow", "maxAngle", "only", "visible", "name", "flipX", "position", "normal", "part"]) if (patch[k] !== undefined) d[k] = patch[k];
      d.rotate = ((d.rotate + 540) % 360) - 180;
      d.width = Math.min(0.2, Math.max(0.002, d.width));
      changed();
    },
    /** Stick a decal on the surface at a world-space point and normal (from a raycast). */
    place(id, point, normal, part = null) {
      const d = byId(id);
      if (!d) return;
      const inv = worldToModel();
      d.position = point.clone().applyMatrix4(inv).toArray();
      d.normal = normal.clone().transformDirection(inv).toArray();
      if (d.only) d.only = part ?? d.only;
      d.part = part;
      changed();
    },
    /** Move a decal one step up or down the stack (later ones draw on top). */
    reorder(id, step) {
      const i = decals.findIndex((x) => x.id === id), j = i + step;
      if (i < 0 || j < 0 || j >= decals.length) return;
      [decals[i], decals[j]] = [decals[j], decals[i]];
      changed();
    },
    remove(id) {
      const i = decals.findIndex((x) => x.id === id);
      if (i >= 0) { decals.splice(i, 1); shrink(); changed(); }
    },

    // ---------------------------------------------------------------- editing
    /** A world point in decal `id`'s box coordinates (inside when |x|,|y| <= 0.5 and |z| <= 1). */
    locate(id, point) {
      const d = byId(id);
      if (!d?.position) return null;
      const q = point.clone().applyMatrix4(worldToModel()).applyMatrix4(matrixFor(d, new THREE.Matrix4()));
      return { x: d.flipX ? -q.x : q.x, y: q.y, z: q.z };
    },
    /** Topmost visible decal drawn at a surface point (world) of `part`, or null. */
    pickAt(point, part = null, margin = 0) {
      for (let i = decals.length - 1; i >= 0; i--) {
        const d = decals[i];
        if (!d.position || d.visible === false || (d.only && part && d.only !== part)) continue;
        const q = this.locate(d.id, point);
        if (q && Math.abs(q.x) <= 0.5 + margin && Math.abs(q.y) <= 0.5 + margin && Math.abs(q.z) <= 1) return d.id;
      }
      return null;
    },
    /** World-space frame for drawing the decal's outline and handles. */
    outline(id) {
      const d = byId(id);
      if (!d?.position) return null;
      const { n, u, v, w, h } = axesOf(d), W = modelToWorld();
      const c = new THREE.Vector3().fromArray(d.position);
      const at = (x, y) => c.clone().addScaledVector(u, x * w).addScaledVector(v, y * h).applyMatrix4(W);
      return {
        centre: c.clone().applyMatrix4(W), corners: [at(-0.5, 0.5), at(0.5, 0.5), at(0.5, -0.5), at(-0.5, -0.5)], top: at(0, 0.5),
        normal: n.clone().transformDirection(W), u: u.clone().transformDirection(W), v: v.clone().transformDirection(W), width: w, height: h,
      };
    },
    normalAt: (hit) => normalAt(THREE, hit),
    surface,
    /** A copy of decal `id` (same picture or text, just above it in the stack) with `patch` applied. */
    async duplicate(id, patch = {}) {
      const d = byId(id);
      if (!d) return null;
      const layer = freeLayer();
      const c = { ...d, ...patch, id: nextId++, layer, position: patch.position ?? (d.position && [...d.position]), normal: patch.normal ?? [...d.normal] };
      decals.splice(decals.indexOf(d) + 1, 0, c);
      upload(c);
      changed();
      return c.id;
    },
    /**
     * Mirror decal `id` to the other side: across the centre line (x = 0, model space), landing on
     * the twin part (left pad -> right pad, L4 -> R4, ...) or the shell. The copy's turn is mirrored;
     * `flip` also flips the picture so the pair is truly symmetric (leave it off for text).
     */
    async mirror(id, { flip = false } = {}) {
      const d = byId(id);
      if (!d?.position) return null;
      const p = [-d.position[0], d.position[1], d.position[2]], n = [-d.normal[0], d.normal[1], d.normal[2]];
      const { position, part } = surface(p, n, Math.max(0.01, d.width)) ?? { position: p, part: twinPart(d.part) };
      const name = / \(mirrored\)$/.test(d.name) ? d.name.replace(/ \(mirrored\)$/, "") : `${d.name} (mirrored)`;
      return this.duplicate(id, { position, normal: n, part, only: d.only ? part : null, rotate: -d.rotate, flipX: flip ? !d.flipX : !!d.flipX, name });
    },
    /**
     * Move by (dx, dy) mm, then back onto the surface. Along the decal's own axes (+x picture right,
     * +y picture up), or along `axes` = { u, v } (model-space directions, e.g. the screen's right/up).
     */
    nudge(id, dxMm, dyMm, axes = null) {
      const d = byId(id);
      if (!d?.position) return;
      const own = axesOf(d), n = own.n;
      const flat = (a) => { const t = new THREE.Vector3().fromArray(a).addScaledVector(n, -new THREE.Vector3().fromArray(a).dot(n)); return t.lengthSq() > 1e-8 ? t.normalize() : null; };
      const u = (axes && flat(axes.u)) || own.u, v = (axes && flat(axes.v)) || own.v;
      const p = new THREE.Vector3().fromArray(d.position).addScaledVector(u, dxMm / 1000).addScaledVector(v, dyMm / 1000);
      const s = surface(p.toArray(), n.toArray());
      if (!s) return;
      d.position = s.position;
      // keep the projection steady over small moves, follow the surface over many
      d.normal = n.lerp(new THREE.Vector3().fromArray(s.normal), 0.5).normalize().toArray();
      if (d.only) d.only = s.part;
      d.part = s.part;
      changed();
    },
    /** Centre of a part's top (inputs) or of the shell's front / back (facing +1 / -1), model space. */
    partCentre(part, facing = 1) {
      const mesh = meshOf(part);
      if (!mesh) return null;
      const f = topFrame(THREE, mesh, root, {}, facing);
      return { position: f.position, normal: f.normal };
    },
    /** Snap decal `id` to the centre of its part: an input's top, or the shell's centre line (x = 0). */
    centre(id) {
      const d = byId(id);
      if (!d?.position) return;
      let c = null;
      if (d.part && d.part !== "Body") c = this.partCentre(d.part, d.normal[2] < 0 ? -1 : 1);
      else {
        // the shell: slide sideways onto the centre line, same height and facing (no sideways lean)
        const n = new THREE.Vector3(0, d.normal[1], d.normal[2]);
        if (n.lengthSq() < 1e-6) n.set(0, 0, 1);
        n.normalize();
        const s = surface([0, d.position[1], d.position[2]], n.toArray(), 0.03);
        if (s) c = { position: s.position, normal: n.toArray() };
      }
      if (!c) return;
      d.position = c.position;
      d.normal = new THREE.Vector3().fromArray(c.normal).normalize().toArray();
      changed();
    },
    toJSON() {
      return decals.map((d) => ({
        ...d.content, name: d.name, width: d.width, rotate: d.rotate, opacity: d.opacity, tint: d.tint, glow: d.glow,
        maxAngle: d.maxAngle, only: d.only, part: d.part ?? null, position: d.position, normal: d.normal, visible: d.visible, flipX: !!d.flipX,
      }));
    },
    async fromJSON(list) {
      decals.length = 0;
      for (const e of Array.isArray(list) ? list.slice(0, MAX) : []) {
        try { byId(await this.add(e)).part = e.part ?? null; } catch (err) { console.warn("decals.js: skipped a saved decal", err); }
      }
      shrink();
      changed();
    },
  };
}

/**
 * Model-space frame of a part's top: { position (on the surface), normal, side (m) }. Inputs use
 * the model's planar UV frame (extras capNormal / uvRight / uvUp / uvSizeMm + TEXCOORD_0); the
 * shell uses its front or back, see below.
 */
function topFrame(THREE, mesh, root, { offsetX = 0, offsetY = 0 } = {}, facing = 1) {
  const g = mesh.geometry, ex = mesh.userData ?? {};
  const M = mesh.material.userData.decal.dcMesh.value; // geometry -> model, rest pose
  const pos = g.attributes.position, uv = g.attributes.uv, cap = g.attributes._cap, nrm = g.attributes.normal;
  const v3 = (a) => new THREE.Vector3().fromArray(a).transformDirection(M);
  const P = new THREE.Vector3(), C = new THREE.Vector3();
  let N, R, U, S;
  if (Array.isArray(ex.capNormal) && Array.isArray(ex.uvRight) && Array.isArray(ex.uvUp) && ex.uvSizeMm && uv) {
    N = v3(ex.capNormal); R = v3(ex.uvRight); U = v3(ex.uvUp); S = ex.uvSizeMm / 1000;
    let n = 0;
    for (let i = 0; i < pos.count; i++) {
      if (cap && cap.getX(i) < 0.5) continue;
      P.fromBufferAttribute(pos, i).applyMatrix4(M)
        .addScaledVector(R, -(uv.getX(i) - 0.5) * S).addScaledVector(U, -(uv.getY(i) - 0.5) * S);
      C.add(P); n++;
    }
    C.divideScalar(Math.max(1, n));
  } else {
    // The shell: its front (facing +1) or back (-1), fitted to the faces that look that way.
    N = new THREE.Vector3(0, 0, facing); R = new THREE.Vector3(facing, 0, 0); U = new THREE.Vector3(0, 1, 0);
    const Nm = new THREE.Vector3();
    let x0 = Infinity, x1 = -Infinity, y0 = Infinity, y1 = -Infinity, h = -Infinity;
    for (let i = 0; i < pos.count; i++) {
      if (nrm && Nm.fromBufferAttribute(nrm, i).transformDirection(M).z * facing < 0.7) continue;
      P.fromBufferAttribute(pos, i).applyMatrix4(M);
      x0 = Math.min(x0, P.x); x1 = Math.max(x1, P.x); y0 = Math.min(y0, P.y); y1 = Math.max(y1, P.y); h = Math.max(h, P.z * facing);
    }
    S = Math.max(x1 - x0, y1 - y0);
    C.set((x0 + x1) / 2, (y0 + y1) / 2, h * facing);
  }
  C.addScaledVector(R, offsetX * S).addScaledVector(U, offsetY * S);
  // Drop onto the surface along the normal (the model may be turned: go through world space).
  root.updateMatrixWorld(true);
  const W = root.matrixWorld, Winv = W.clone().invert();
  const from = C.clone().addScaledVector(N, 0.05).applyMatrix4(W);
  const dir = N.clone().negate().transformDirection(W);
  const hit = new THREE.Raycaster(from, dir, 0, 0.2).intersectObject(mesh, false)[0];
  const position = hit ? hit.point.applyMatrix4(Winv) : C;
  return { position: position.toArray(), normal: N.toArray(), side: S };
}

/** Left/right twin of a part (LeftPad <-> RightPad, L4 <-> R4, Lb <-> Rb, ...); others map to themselves. */
function twinPart(part) {
  if (!part) return part;
  if (part === "LeftPad") return "RightPad";
  if (part === "RightPad") return "LeftPad";
  if (/^L(b|t|3|4|5)$/.test(part)) return "R" + part.slice(1);
  if (/^R(b|t|3|4|5)$/.test(part)) return "L" + part.slice(1);
  return part;
}

/** Smooth world-space normal of a raycast hit: the face's vertex normals, blended barycentrically. */
function normalAt(THREE, hit) {
  const o = hit.object, g = o.geometry, n = g.attributes.normal, face = hit.face;
  if (!face) return new THREE.Vector3(0, 0, 1);
  if (!n) return face.normal.clone().transformDirection(o.matrixWorld);
  const pos = g.attributes.position;
  const A = new THREE.Vector3().fromBufferAttribute(pos, face.a), B = new THREE.Vector3().fromBufferAttribute(pos, face.b), C = new THREE.Vector3().fromBufferAttribute(pos, face.c);
  const bc = THREE.Triangle.getBarycoord(o.worldToLocal(hit.point.clone()), A, B, C, new THREE.Vector3());
  if (!bc || !Number.isFinite(bc.x)) return face.normal.clone().transformDirection(o.matrixWorld);
  const out = new THREE.Vector3()
    .addScaledVector(new THREE.Vector3().fromBufferAttribute(n, face.a), bc.x)
    .addScaledVector(new THREE.Vector3().fromBufferAttribute(n, face.b), bc.y)
    .addScaledVector(new THREE.Vector3().fromBufferAttribute(n, face.c), bc.z);
  if (out.lengthSq() < 1e-12 || out.dot(face.normal) < 0) out.copy(face.normal); // odd crease data
  return out.normalize().transformDirection(o.matrixWorld);
}
