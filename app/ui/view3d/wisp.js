// Trackpad dust: fine white powder on each pad top, moved by a small real-time air simulation
// (on the CPU) that the thumb drives.
//
//   - Air: a 48x48 Stable Fluids grid per pad (Stam 1999): semi-Lagrangian advection, vorticity
//     confinement (Fedkiw et al. 2001), damping, and a Jacobi pressure projection. The thumb is a
//     moving solid disc (swept as a capsule between frames) that forces its velocity on the air;
//     the projection routes the air around it, giving a bow wave in front, a wake behind, and
//     vortices shed at the sides. Pressing down is a mass source (div u = s), so touch-down,
//     firm press and click push the air outward in the same field.
//   - Dust: up to POOL grains per pad with inertia (they lag the air and coast after it slows),
//     surface friction, a little random diffusion and ploughing by the thumb disc. A grain that
//     reaches the pad rim (a distance field of the real cap shape; the air sees it as a wall) is
//     gone. New grains are kicked up round a moving thumb (more with distance travelled and
//     pressure) and in bursts on impacts.
//   - Surface: a shader patch on the pad material (chained after designs / decals, masked to the
//     pad top by `_cap`) darkens a band under each impact ring and leaves a very
//     faint dent under the thumb, so the dust reads on light pads too.
//   - Idle: when no grain is alive and the air has settled, nothing is simulated, uploaded or
//     drawn, and step() returns false.
//
// Inputs per frame: touching, click bit, finger x/y (-1..1, +y up) and pressure z (0..1: resting
// thumb ~0.04, click ~0.75; without a pressure reading (0) the click bit stands in).
import { patchShader } from "./designs.js";

const G = 48;            // air grid cells per side
const JACOBI = 22;       // pressure iterations (warm-started)
const POOL = 7000;       // grains per pad
const DENSITY = 1.3;     // grain count multiplier for every burst and the trail
const IMPACTS = 4;       // surface shadow rings
const HGRID = 10;        // pad-height grid
const MM = 0.001;
const MIST = [0.95, 0.965, 1.0]; // cool white (linear)

const clamp01 = (x) => (x < 0 ? 0 : x > 1 ? 1 : x);
const approach = (v, to, dt, tau) => v + (to - v) * (1 - Math.exp(-dt / tau));
const rand = (a, b) => a + Math.random() * (b - a);

/** Bilinear sample of an n x n cell-centred grid `f` at grid coordinates (gx, gy), clamped to the grid. */
function bilerp(f, n, gx, gy) {
  gx = gx < 0 ? 0 : gx > n - 1.001 ? n - 1.001 : gx;
  gy = gy < 0 ? 0 : gy > n - 1.001 ? n - 1.001 : gy;
  const i0 = gx | 0, j0 = gy | 0, sx = gx - i0, sy = gy - j0, k = i0 + n * j0;
  return (f[k] * (1 - sx) + f[k + 1] * sx) * (1 - sy) + (f[k + n] * (1 - sx) + f[k + n + 1] * sx) * sy;
}

// ---------------------------------------------------------------- surface shader patch
function patchSurface(THREE, mesh, u) {
  const cap = !!mesh.geometry.attributes._cap;
  patchShader(mesh.material, "|dust" + (cap ? "C" : ""), (shader) => {
    Object.assign(shader.uniforms, u);
    shader.vertexShader = shader.vertexShader
      .replace("#include <common>", `#include <common>\nvarying vec2 vDustUv;${cap ? "\n#ifndef SK_CAP\nattribute float _cap;\n#endif\nvarying float vDustCap;" : ""}`)
      .replace("#include <begin_vertex>", `#include <begin_vertex>\nvDustUv = uv;${cap ? "\nvDustCap = _cap;" : ""}`);
    shader.fragmentShader = shader.fragmentShader
      .replace("#include <common>", `#include <common>
varying vec2 vDustUv;${cap ? "\nvarying float vDustCap;" : ""}
uniform vec4 uDustRing[${IMPACTS}]; // u, v, radius (mm), amount
uniform vec4 uDustDent;             // u, v, radius (mm), amount
uniform float uDustMm, uDustOn;`)
      .replace("#include <emissivemap_fragment>", `#include <emissivemap_fragment>
if (uDustOn > 0.5) {
  ${cap ? "float dc = step(0.5, vDustCap);" : "float dc = 1.0;"}
  float shade = 0.0;
  for (int i = 0; i < ${IMPACTS}; i++) {
    vec4 r = uDustRing[i];
    if (r.w <= 0.0) continue;
    float d = length((vDustUv - r.xy) * uDustMm);
    float w = 0.8 + r.z * 0.25;
    shade += r.w * exp(-pow((d - r.z * 0.85) / w, 2.0));
  }
  float dd = length((vDustUv - uDustDent.xy) * uDustMm);
  shade += uDustDent.w * exp(-dd * dd / max(uDustDent.z * uDustDent.z, 0.25));
  diffuseColor.rgb *= 1.0 - dc * min(shade, 0.45);
}`);
  });
}

// ---------------------------------------------------------------- grain material
function grainMaterial(THREE) {
  return new THREE.ShaderMaterial({
    uniforms: { uColor: { value: new THREE.Color().setRGB(MIST[0], MIST[1], MIST[2]) }, uViewH: { value: 760 }, uMaxPx: { value: 256 } },
    vertexShader: /* glsl */`
      attribute vec2 aP;   // size (diameter, local units), alpha
      uniform float uViewH, uMaxPx;
      varying float vA, vPx;
      void main() {
        if (aP.y <= 0.002) { gl_Position = vec4(2.0, 2.0, 2.0, 1.0); gl_PointSize = 0.0; vA = 0.0; vPx = 0.0; return; }
        vec4 mv = modelViewMatrix * vec4(position, 1.0);
        float dist = max(-mv.z, 1e-4);
        float diam = aP.x * length(modelViewMatrix[0].xyz);
        float px = diam * projectionMatrix[1][1] * uViewH * 0.5 / dist;
        mv.xyz *= max(0.2, (dist - diam * 0.5) / dist); // depth-test the grain's front, not its centre
        gl_Position = projectionMatrix * mv;
        float shown = max(px, 1.0);
        gl_PointSize = min(shown, uMaxPx);
        vA = aP.y * min(1.0, px / shown);   // sub-pixel grains: coverage becomes alpha (powder, not dots)
        vPx = shown;
      }`,
    fragmentShader: /* glsl */`
      uniform vec3 uColor;
      varying float vA, vPx;
      void main() {
        vec2 c = gl_PointCoord * 2.0 - 1.0;
        float d2 = dot(c, c);
        if (d2 > 1.0 || vA <= 0.002) discard;
        vec3 col = uColor;
        float a = vPx < 2.5 ? 1.0 : smoothstep(1.0, 0.55, d2);
        if (vPx > 3.0) col = mix(uColor * 0.55, uColor, smoothstep(0.95, 0.45, d2)); // darker rim reads on light pads
        gl_FragColor = vec4(col, a * vA);
        #include <colorspace_fragment>
      }`,
    transparent: true,
    depthWrite: false,
    depthTest: true,
    toneMapped: false,
  });
}

// ---------------------------------------------------------------- one pad
/**
 * @param mesh   pad mesh (LeftPad / RightPad) with TEXCOORD_0 and, ideally, `_cap` + extras
 * @param opts   { renderer }
 * @returns { step(now, dt, touching, down, x, y, z) -> true while anything is visible or moving
 *            (dt in seconds; `now` is not used), setColor(css) }
 */
export function createWisp(THREE, mesh, { renderer }) {
  const geom = mesh.geometry, ex = mesh.userData ?? {};
  geom.computeBoundingBox();
  const bb = geom.boundingBox;
  const vec = (a, d) => (Array.isArray(a) && a.length === 3 ? new THREE.Vector3().fromArray(a) : d);
  const R = vec(ex.uvRight, new THREE.Vector3(1, 0, 0)).normalize();
  const U = vec(ex.uvUp, new THREE.Vector3(0, 1, 0)).normalize();
  const N = vec(ex.capNormal, new THREE.Vector3().crossVectors(R, U)).normalize();
  const S = (ex.uvSizeMm ? ex.uvSizeMm * MM : bb.max.x - bb.min.x) || 0.036; // pad width, metres
  const padMm = S / MM, halfPad = padMm / 2;
  // ---- pad shape: the cap triangles rasterised in uv space, then a signed distance field (mm,
  // > 0 inside). The pads sit rotated inside their uv square, so the walls follow the real shape.
  const MR = 96, mCell = padMm / MR;
  const inside = new Uint8Array(MR * MR);
  {
    const idx = geom.index, tri = idx ? idx.count / 3 : (geom.attributes.position.count / 3) | 0;
    const vi = (t, k) => (idx ? idx.getX(3 * t + k) : 3 * t + k);
    const capOk = (i) => (geom.attributes._cap ? geom.attributes._cap.getX(i) > 0.5 : true);
    const uvA = geom.attributes.uv;
    if (uvA) for (let t = 0; t < tri; t++) {
      const a = vi(t, 0), b = vi(t, 1), c = vi(t, 2);
      if (!capOk(a) || !capOk(b) || !capOk(c)) continue;
      const ax = uvA.getX(a) * MR, ay = uvA.getY(a) * MR, bx = uvA.getX(b) * MR, by = uvA.getY(b) * MR, cx = uvA.getX(c) * MR, cy = uvA.getY(c) * MR;
      const den = (by - cy) * (ax - cx) + (cx - bx) * (ay - cy);
      if (Math.abs(den) < 1e-9) continue;
      const x0 = Math.max(0, Math.floor(Math.min(ax, bx, cx))), x1 = Math.min(MR - 1, Math.ceil(Math.max(ax, bx, cx)));
      const y0 = Math.max(0, Math.floor(Math.min(ay, by, cy))), y1 = Math.min(MR - 1, Math.ceil(Math.max(ay, by, cy)));
      for (let y = y0; y <= y1; y++) for (let x = x0; x <= x1; x++) {
        const px = x + 0.5, py = y + 0.5;
        const w0 = ((by - cy) * (px - cx) + (cx - bx) * (py - cy)) / den, w1 = ((cy - ay) * (px - cx) + (ax - cx) * (py - cy)) / den;
        if (w0 >= -1e-4 && w1 >= -1e-4 && w0 + w1 <= 1 + 1e-4) inside[x + MR * y] = 1;
      }
    }
    let any = 0; for (let k = 0; k < inside.length; k++) any += inside[k];
    if (any < MR * MR * 0.2) { // no usable cap: a rounded square
      for (let y = 0; y < MR; y++) for (let x = 0; x < MR; x++) {
        const qx = Math.abs((x + 0.5) * mCell - halfPad) - (halfPad - 7), qy = Math.abs((y + 0.5) * mCell - halfPad) - (halfPad - 7);
        inside[x + MR * y] = Math.hypot(Math.max(qx, 0), Math.max(qy, 0)) + Math.min(Math.max(qx, qy), 0) < 6 ? 1 : 0;
      }
    }
  }
  const sdf = (() => { // two-pass chamfer distance, inside minus outside
    const dist = (want) => {
      const d = new Float32Array(MR * MR);
      for (let k = 0; k < d.length; k++) d[k] = inside[k] === want ? 1e6 : 0;
      const D = Math.SQRT2;
      for (let y = 0; y < MR; y++) for (let x = 0; x < MR; x++) {
        const k = x + MR * y; let v = d[k];
        if (x > 0) v = Math.min(v, d[k - 1] + 1);
        if (y > 0) { v = Math.min(v, d[k - MR] + 1); if (x > 0) v = Math.min(v, d[k - MR - 1] + D); if (x < MR - 1) v = Math.min(v, d[k - MR + 1] + D); }
        d[k] = v;
      }
      for (let y = MR - 1; y >= 0; y--) for (let x = MR - 1; x >= 0; x--) {
        const k = x + MR * y; let v = d[k];
        if (x < MR - 1) v = Math.min(v, d[k + 1] + 1);
        if (y < MR - 1) { v = Math.min(v, d[k + MR] + 1); if (x < MR - 1) v = Math.min(v, d[k + MR + 1] + D); if (x > 0) v = Math.min(v, d[k + MR - 1] + D); }
        d[k] = v;
      }
      return d;
    };
    const din = dist(1), dout = dist(0), out = new Float32Array(MR * MR);
    for (let k = 0; k < out.length; k++) out[k] = (inside[k] ? din[k] - 0.5 : 0.5 - dout[k]) * mCell;
    return out;
  })();
  /** Signed distance to the pad edge (mm, > 0 inside) at pad point (x, y). */
  const edgeDist = (x, y) => bilerp(sdf, MR, (x + halfPad) / mCell - 0.5, (y + halfPad) / mCell - 0.5);
  const EDGE = 1.2; // the pad is a box: grains die this far (mm) inside the rim
  const FADE = 2.0; // ...and fade out over this distance before reaching it (no piling at the edge)

  // ---- pad frame: plane origin and a coarse height grid (mm along N) from the cap vertices
  const P = geom.attributes.position, UV = geom.attributes.uv, CAP = geom.attributes._cap, NOR = geom.attributes.normal;
  const O = new THREE.Vector3();
  const hSum = new Float32Array(HGRID * HGRID), hCnt = new Uint16Array(HGRID * HGRID);
  const p = new THREE.Vector3(), n = new THREE.Vector3();
  const isCap = (i) => (CAP ? CAP.getX(i) > 0.5 : NOR ? n.fromBufferAttribute(NOR, i).dot(N) > 0.9 : true);
  let cnt = 0;
  if (UV) {
    for (let i = 0; i < P.count; i++) {
      if (!isCap(i)) continue;
      p.fromBufferAttribute(P, i).addScaledVector(R, -UV.getX(i) * S).addScaledVector(U, -UV.getY(i) * S);
      O.add(p); cnt++;
    }
  }
  if (cnt) {
    O.divideScalar(cnt);
    for (let i = 0; i < P.count; i++) {
      if (!isCap(i)) continue;
      const u = UV.getX(i), v = UV.getY(i);
      p.fromBufferAttribute(P, i).sub(O).addScaledVector(R, -u * S).addScaledVector(U, -v * S);
      const c = Math.min(HGRID - 1, Math.max(0, Math.floor(u * HGRID))) + HGRID * Math.min(HGRID - 1, Math.max(0, Math.floor(v * HGRID)));
      hSum[c] += p.dot(N) / MM; hCnt[c]++;
    }
  } else {
    bb.getCenter(O).addScaledVector(R, -S / 2).addScaledVector(U, -S / 2);
  }
  let hMean = 0, hN = 0;
  for (let c = 0; c < HGRID * HGRID; c++) if (hCnt[c]) { hMean += hSum[c] / hCnt[c]; hN++; }
  hMean = hN ? hMean / hN : 0;
  const hGrid = new Float32Array(HGRID * HGRID);
  for (let c = 0; c < hGrid.length; c++) hGrid[c] = hCnt[c] ? hSum[c] / hCnt[c] : hMean;
  const C0 = O.clone().addScaledVector(R, S / 2).addScaledVector(U, S / 2); // pad centre
  const height = (x, y) => { // mm along N at pad-plane point (mm from centre)
    const gx = (x / padMm + 0.5) * HGRID - 0.5, gy = (y / padMm + 0.5) * HGRID - 0.5;
    const x0 = Math.max(0, Math.min(HGRID - 2, Math.floor(gx))), y0 = Math.max(0, Math.min(HGRID - 2, Math.floor(gy)));
    const fx = clamp01(gx - x0), fy = clamp01(gy - y0), i = x0 + HGRID * y0;
    return (hGrid[i] * (1 - fx) + hGrid[i + 1] * fx) * (1 - fy) + (hGrid[i + HGRID] * (1 - fx) + hGrid[i + HGRID + 1] * fx) * fy;
  };

  // ---- surface uniforms
  const su = {
    uDustRing: { value: Array.from({ length: IMPACTS }, () => new THREE.Vector4()) },
    uDustDent: { value: new THREE.Vector4() },
    uDustMm: { value: padMm },
    uDustOn: { value: 0 },
  };
  patchSurface(THREE, mesh, su);

  // ---- grains (render)
  const posA = new Float32Array(POOL * 3), parA = new Float32Array(POOL * 2);
  const geo = new THREE.BufferGeometry();
  geo.setAttribute("position", new THREE.BufferAttribute(posA, 3).setUsage(THREE.DynamicDrawUsage));
  geo.setAttribute("aP", new THREE.BufferAttribute(parA, 2).setUsage(THREE.DynamicDrawUsage));
  const gMat = grainMaterial(THREE);
  const pts = new THREE.Points(geo, gMat);
  pts.frustumCulled = false;
  pts.raycast = () => {};
  pts.renderOrder = 5;
  pts.visible = false;
  mesh.add(pts);
  const gl = renderer.getContext();
  try { gMat.uniforms.uMaxPx.value = Math.max(16, gl.getParameter(gl.ALIASED_POINT_SIZE_RANGE)[1] || 64); } catch {}

  // ---- air grid (cell (i, j) centre at x = (i + 0.5) h - halfPad, mm; velocities mm/s)
  const h = padMm / G, NC = G * G;
  let vu = new Float32Array(NC), vv = new Float32Array(NC), tu = new Float32Array(NC), tv = new Float32Array(NC);
  const pr = new Float32Array(NC), pr2 = new Float32Array(NC), dv = new Float32Array(NC), src = new Float32Array(NC);
  const solid = new Uint8Array(NC), curl = new Float32Array(NC), wall = new Uint8Array(NC);
  for (let j = 0; j < G; j++) for (let i = 0; i < G; i++) wall[i + G * j] = i === 0 || j === 0 || i === G - 1 || j === G - 1 || edgeDist((i + 0.5) * h - halfPad, (j + 0.5) * h - halfPad) < 0.2 ? 1 : 0;
  let airOn = false, srcOn = false;

  // ---- grain state (pad-plane mm)
  const X = new Float32Array(POOL), Y = new Float32Array(POOL), VX = new Float32Array(POOL), VY = new Float32Array(POOL);
  const AGE = new Float32Array(POOL), LIFE = new Float32Array(POOL), SIZE = new Float32Array(POOL), A0 = new Float32Array(POOL);
  const LIFT = new Float32Array(POOL), TAU = new Float32Array(POOL);
  // swarm grains (kicked up by a dragging thumb) chase the thumb like bees: 1 = swarm; phase/orbit per grain
  const SW = new Uint8Array(POOL), PH = new Float32Array(POOL), ORB = new Float32Array(POOL);
  let next = 0, live = 0;

  // ---- finger
  let touching = false, wasDown = false;
  let fx = 0, fy = 0, px0 = 0, py0 = 0, fvx = 0, fvy = 0, fr = 3.2;
  let q = 0, qShock = 0, lastShock = -1, clock = 0, spawnAcc = 0;
  let dent = 0;
  const rings = Array.from({ length: IMPACTS }, () => ({ x: 0, y: 0, t0: -1e9, v: 0, k: 1, s: 0, life: 0 }));
  let ringNext = 0;
  const dbs = new THREE.Vector2();

  // ---------------------------------------------------------- grid helpers
  /** An air field at pad point (x, y) mm. */
  const sample = (f, x, y) => bilerp(f, G, (x + halfPad) / h - 0.5, (y + halfPad) / h - 0.5);
  /** Add a Gaussian mass source (1/s peak) at (x, y). */
  function source(x, y, sigma, s) {
    const r = Math.ceil((2.5 * sigma) / h), ci = Math.floor((x + halfPad) / h), cj = Math.floor((y + halfPad) / h);
    for (let j = Math.max(1, cj - r); j <= Math.min(G - 2, cj + r); j++) {
      for (let i = Math.max(1, ci - r); i <= Math.min(G - 2, ci + r); i++) {
        const dx = (i + 0.5) * h - halfPad - x, dy = (j + 0.5) * h - halfPad - y;
        src[i + G * j] += s * Math.exp(-(dx * dx + dy * dy) / (2 * sigma * sigma));
      }
    }
    srcOn = airOn = true;
  }

  function simulate(dt) {
    // 1. finger: solid capsule from the last position to now, forced to the finger's velocity
    solid.set(wall);
    if (touching) {
      const ax = px0, ay = py0, bx = fx, by = fy, abx = bx - ax, aby = by - ay, ab2 = abx * abx + aby * aby + 1e-9;
      const rr = fr + h * 1.5, ci0 = Math.floor((Math.min(ax, bx) - rr + halfPad) / h), ci1 = Math.ceil((Math.max(ax, bx) + rr + halfPad) / h);
      const cj0 = Math.floor((Math.min(ay, by) - rr + halfPad) / h), cj1 = Math.ceil((Math.max(ay, by) + rr + halfPad) / h);
      for (let j = Math.max(1, cj0); j <= Math.min(G - 2, cj1); j++) {
        for (let i = Math.max(1, ci0); i <= Math.min(G - 2, ci1); i++) {
          const x = (i + 0.5) * h - halfPad, y = (j + 0.5) * h - halfPad;
          const t = clamp01(((x - ax) * abx + (y - ay) * aby) / ab2), dx = x - ax - abx * t, dy = y - ay - aby * t;
          const d = Math.sqrt(dx * dx + dy * dy), k = i + G * j;
          if (wall[k]) continue;
          if (d < fr) { solid[k] = 1; vu[k] = fvx; vv[k] = fvy; }
          else if (d < rr) { const w = 0.5 * (1 - (d - fr) / (rr - fr)); vu[k] += (fvx - vu[k]) * w; vv[k] += (fvy - vv[k]) * w; } // no-slip skin
        }
      }
    }
    // 2. advect velocity through itself (semi-Lagrangian)
    const s = dt / h;
    for (let j = 1; j < G - 1; j++) {
      for (let i = 1; i < G - 1; i++) {
        const k = i + G * j;
        if (solid[k]) { tu[k] = vu[k]; tv[k] = vv[k]; continue; }
        let x = i - vu[k] * s, y = j - vv[k] * s;
        x = x < 0.5 ? 0.5 : x > G - 1.5 ? G - 1.5 : x;
        y = y < 0.5 ? 0.5 : y > G - 1.5 ? G - 1.5 : y;
        const i0 = x | 0, j0 = y | 0, sx = x - i0, sy = y - j0, m = i0 + G * j0;
        tu[k] = (vu[m] * (1 - sx) + vu[m + 1] * sx) * (1 - sy) + (vu[m + G] * (1 - sx) + vu[m + G + 1] * sx) * sy;
        tv[k] = (vv[m] * (1 - sx) + vv[m + 1] * sx) * (1 - sy) + (vv[m + G] * (1 - sx) + vv[m + G + 1] * sx) * sy;
      }
    }
    [vu, tu] = [tu, vu]; [vv, tv] = [tv, vv];
    for (let k = 0; k < NC; k++) if (wall[k]) { vu[k] = 0; vv[k] = 0; }
    // 3. vorticity confinement + damping
    for (let j = 1; j < G - 1; j++) for (let i = 1; i < G - 1; i++) {
      const k = i + G * j;
      curl[k] = ((vv[k + 1] - vv[k - 1]) - (vu[k + G] - vu[k - G])) / (2 * h);
    }
    const eps = 2.6, damp = Math.exp(-dt * 4.5); // air calms in ~0.25 s
    let peak = 0;
    for (let j = 2; j < G - 2; j++) {
      for (let i = 2; i < G - 2; i++) {
        const k = i + G * j;
        if (solid[k]) continue;
        const gx = (Math.abs(curl[k + 1]) - Math.abs(curl[k - 1])) * 0.5, gy = (Math.abs(curl[k + G]) - Math.abs(curl[k - G])) * 0.5;
        const len = Math.sqrt(gx * gx + gy * gy) + 1e-5, w = curl[k];
        vu[k] = (vu[k] + dt * eps * h * (gy / len) * w) * damp;
        vv[k] = (vv[k] - dt * eps * h * (gx / len) * w) * damp;
      }
    }
    // closed pad walls: no flow through the border
    for (let i = 0; i < G; i++) { vu[i] = vv[i] = vu[i + G * (G - 1)] = vv[i + G * (G - 1)] = 0; vu[G * i] = vv[G * i] = vu[G * i + G - 1] = vv[G * i + G - 1] = 0; }
    // 4. projection: div u = src (mass source for pressing), solid finger cells are Neumann walls
    for (let j = 1; j < G - 1; j++) for (let i = 1; i < G - 1; i++) {
      const k = i + G * j;
      dv[k] = solid[k] ? 0 : ((vu[k + 1] - vu[k - 1]) + (vv[k + G] - vv[k - G])) / (2 * h) - src[k];
    }
    const h2 = h * h;
    let a = pr, b = pr2;
    for (let it = 0; it < JACOBI; it++) {
      for (let j = 1; j < G - 1; j++) {
        for (let i = 1; i < G - 1; i++) {
          const k = i + G * j;
          if (solid[k]) { b[k] = a[k]; continue; }
          const c = a[k];
          const l = solid[k - 1] || i === 1 ? c : a[k - 1], r = solid[k + 1] || i === G - 2 ? c : a[k + 1];
          const d = solid[k - G] || j === 1 ? c : a[k - G], u = solid[k + G] || j === G - 2 ? c : a[k + G];
          b[k] = (l + r + d + u - h2 * dv[k]) * 0.25;
        }
      }
      const t = a; a = b; b = t;
    }
    if (a !== pr) pr.set(a);
    for (let j = 1; j < G - 1; j++) {
      for (let i = 1; i < G - 1; i++) {
        const k = i + G * j;
        if (solid[k]) continue;
        const c = pr[k];
        const l = solid[k - 1] || i === 1 ? c : pr[k - 1], r = solid[k + 1] || i === G - 2 ? c : pr[k + 1];
        const d = solid[k - G] || j === 1 ? c : pr[k - G], u = solid[k + G] || j === G - 2 ? c : pr[k + G];
        vu[k] -= (r - l) / (2 * h); vv[k] -= (u - d) / (2 * h);
        const sp = vu[k] * vu[k] + vv[k] * vv[k];
        if (sp > peak) peak = sp;
      }
    }
    // 5. sources fade quickly (the squeeze lasts as long as the press)
    if (srcOn) {
      const f = Math.exp(-dt / 0.06);
      let any = false;
      for (let k = 0; k < NC; k++) { src[k] *= f; if (src[k] > 0.05) any = true; }
      if (!any) { src.fill(0); srcOn = false; }
    }
    return Math.sqrt(peak);
  }

  // ---------------------------------------------------------- grains
  function spawn(x, y, vx, vy, life, size, alpha) {
    if (edgeDist(x, y) < EDGE + FADE * 0.5) return -1; // never born at (or past) the rim
    const i = next; next = (next + 1) % POOL;
    X[i] = x; Y[i] = y; VX[i] = vx; VY[i] = vy;
    AGE[i] = 0; LIFE[i] = life; SIZE[i] = size; A0[i] = alpha;
    LIFT[i] = rand(0.03, 0.3); TAU[i] = rand(0.05, 0.11);
    SW[i] = 0; PH[i] = Math.random() * 6.283; ORB[i] = Math.random() < 0.5 ? -1 : 1;
    return i;
  }
  /** Radial burst of grains from the thumb rim (impacts). */
  function burst(nG, speed, life, alpha) {
    nG = Math.round(nG * DENSITY);
    for (let k = 0; k < nG; k++) {
      const a = Math.random() * Math.PI * 2, c = Math.cos(a), s = Math.sin(a), r = fr * rand(0.7, 1.05), v = speed * rand(0.35, 1);
      spawn(fx + c * r, fy + s * r, c * v + fvx * 0.3, s * v + fvy * 0.3, rand(life[0], life[1]), rand(0.12, 0.3), rand(alpha[0], alpha[1]));
    }
  }
  function ring(v, k, s, life) {
    const r = rings[ringNext]; ringNext = (ringNext + 1) % IMPACTS;
    r.x = fx; r.y = fy; r.t0 = clock; r.v = v; r.k = k; r.s = s; r.life = life;
  }
  function impact(kind, qq) {
    if (kind === "down") { source(fx, fy, fr * 0.7, 25 + 55 * qq); burst(Math.round(300 + 500 * qq), 30 + 50 * qq, [0.5, 1.0], [0.55, 0.95]); ring(30 + 40 * qq, 5.5, 0.08 + 0.1 * qq, 0.5); }
    else if (kind === "shock") { source(fx, fy, fr * 0.8, 50 + 70 * qq); burst(Math.round(600 + 800 * qq), 60 + 40 * qq, [0.5, 0.9], [0.6, 1]); ring(60 + 30 * qq, 6, 0.12 + 0.14 * qq, 0.55); }
    else { source(fx, fy, fr * 0.8, 140); burst(1400, 110, [0.45, 0.75], [0.7, 1]); ring(95, 6.5, 0.3, 0.5); }
  }

  function step(now, dt, isTouching, isDown, x, y, z) {
    clock += dt;
    // ---- input: pressure, finger position and velocity (smoothed delta, no spike on contact)
    const real = z > 0;
    const pz = isTouching ? (real ? z : isDown ? 0.8 : 0.06) : 0;
    const qWant = Math.sqrt(clamp01(pz / 0.75));
    const qPrev = q;
    q = approach(q, qWant, dt, 0.03);
    const qRate = dt > 0 ? (q - qPrev) / dt : 0;
    px0 = fx; py0 = fy;
    let moved = 0;
    if (isTouching) {
      const tx = x * 0.47 * padMm, ty = y * 0.47 * padMm;
      if (!touching) { fx = px0 = tx; fy = py0 = ty; fvx = fvy = 0; q = qWant; qShock = qWant; }
      else {
        fx = approach(fx, tx, dt, 0.012); fy = approach(fy, ty, dt, 0.012);
        if (dt > 0) {
          let rvx = (fx - px0) / dt, rvy = (fy - py0) / dt;
          const sp = Math.hypot(rvx, rvy);
          if (sp > 600) { rvx *= 600 / sp; rvy *= 600 / sp; }
          fvx = approach(fvx, rvx, dt, 0.04); fvy = approach(fvy, rvy, dt, 0.04);
        }
        moved = Math.hypot(fx - px0, fy - py0);
      }
      fr = 3.2 + 2.8 * q;
    }
    // ---- events
    if (isTouching && !touching) { touching = true; impact("down", qWant); lastShock = clock; airOn = true; }
    else if (isTouching) {
      if (isDown && !wasDown) { impact("click", q); lastShock = clock; qShock = Math.max(qShock, q); }
      else if (real && !isDown && qRate > 2 && q - qShock > 0.16 && clock - lastShock > 0.12) { impact("shock", clamp01((q - qShock) * 1.6)); lastShock = clock; qShock = q; }
      if (q < qShock - 0.12) qShock = q;
      if (real && qRate > 0.5) source(fx, fy, fr * 0.7, qRate * 6); // pressing in squeezes air out
      if (moved > 0.01) airOn = true;
    } else if (touching) {
      // lift: the thumb leaves; a gentle inflow and a few grains settle
      for (let k = 0; k < 40; k++) { const a = Math.random() * Math.PI * 2, r = fr * rand(0.2, 1); spawn(fx + Math.cos(a) * r, fy + Math.sin(a) * r, fvx * 0.4, fvy * 0.4, rand(0.4, 0.8), rand(0.12, 0.25), rand(0.2, 0.4)); }
    }
    touching = isTouching;
    wasDown = isDown && isTouching;

    // ---- kick up dust at the leading edge of a moving thumb (proportional to distance travelled)
    if (touching && moved > 0.01 && dt > 0) {
      spawnAcc += moved * (16 + 19 * q) * DENSITY; // dense swarm while dragging
      const sp = Math.hypot(fvx, fvy) + 1e-6, dx = fvx / sp, dy = fvy / sp;
      while (spawnAcc >= 1) {
        spawnAcc -= 1;
        // all round the thumb, a little biased forward, so the cloud surrounds it
        const a = Math.atan2(dy, dx) + rand(-2.6, 2.6), c = Math.cos(a), s = Math.sin(a), r = fr * rand(0.95, 1.7);
        const out = sp * rand(0.05, 0.3);
        const i = spawn(fx + c * r, fy + s * r, fvx * rand(0.6, 1.0) + c * out, fvy * rand(0.6, 1.0) + s * out, rand(0.25, 0.52), rand(0.2, 0.45), rand(0.75, 1)); // swarm grains: a bit bigger so the cloud has weight
        if (i >= 0) SW[i] = 1;
      }
    }

    // ---- air
    let peak = 0;
    if (airOn && dt > 0) {
      peak = simulate(Math.min(dt, 1 / 30));
      if (peak < 0.5 && !srcOn && !(touching && moved > 0.01)) { airOn = false; vu.fill(0); vv.fill(0); pr.fill(0); }
    }

    // ---- grains: inertia toward the air, friction, diffusion, ploughing, pad edge
    live = 0;
    if (dt > 0) {
      const fric = Math.exp(-dt * 2.2);
      const cx = C0.x, cy = C0.y, cz = C0.z;
      for (let i = 0; i < POOL; i++) {
        const o = 3 * i;
        if (AGE[i] >= LIFE[i]) { if (parA[2 * i + 1] !== 0) parA[2 * i + 1] = 0; continue; }
        AGE[i] += dt;
        if (AGE[i] >= LIFE[i]) { parA[2 * i + 1] = 0; continue; }
        let gx = X[i], gy = Y[i];
        if (airOn) {
          const au = sample(vu, gx, gy), av = sample(vv, gx, gy), k = 1 - Math.exp(-dt / TAU[i]);
          VX[i] += (au - VX[i]) * k; VY[i] += (av - VY[i]) * k;
          const jit = Math.sqrt(au * au + av * av) * 0.35 * Math.sqrt(dt);
          VX[i] += (Math.random() - 0.5) * jit; VY[i] += (Math.random() - 0.5) * jit;
        }
        // swarm: chase a loose ring round the thumb, circle it and buzz (bees, not a smear)
        if (SW[i] && touching) {
          const dx = fx - gx, dy = fy - gy, d = Math.hypot(dx, dy) + 1e-4, ux = dx / d, uy = dy / d;
          const ring = fr * 1.45, pull = (d - ring) * (26 + 22 * q);          // spring toward the ring
          const orbit = ORB[i] * (60 + 40 * q) * Math.min(1, d / ring);      // circling, mm/s²
          const t = AGE[i] * 23 + PH[i], buzz = 140;                         // per-grain wobble
          VX[i] += (ux * pull - uy * orbit + Math.sin(t) * buzz) * dt;
          VY[i] += (uy * pull + ux * orbit + Math.cos(t * 1.31) * buzz) * dt;
          VX[i] += (fvx - VX[i]) * (1 - Math.exp(-dt / 0.12));              // carried along with the thumb
          VY[i] += (fvy - VY[i]) * (1 - Math.exp(-dt / 0.12));
        }
        VX[i] *= fric; VY[i] *= fric;
        gx += VX[i] * dt; gy += VY[i] * dt;
        // the thumb ploughs grains out of its way
        if (touching) {
          const dx = gx - fx, dy = gy - fy, d2 = dx * dx + dy * dy;
          if (d2 < fr * fr) {
            const d = Math.sqrt(d2) + 1e-4, nx = dx / d, ny = dy / d;
            gx = fx + nx * fr; gy = fy + ny * fr;
            const rel = (VX[i] - fvx) * nx + (VY[i] - fvy) * ny;
            if (rel < 0) { VX[i] -= rel * nx * 1.2; VY[i] -= rel * ny * 1.2; }
          }
        }
        // the pad is a box: a grain that reaches the rim (or leaves the pad square) is gone at
        // once, nothing is pushed along the edge, so dust can't pile in corners or escape
        const ed = edgeDist(gx, gy);
        if (ed < EDGE || Math.abs(gx) > halfPad || Math.abs(gy) > halfPad) {
          LIFE[i] = AGE[i]; parA[2 * i + 1] = 0; continue;
        }
        X[i] = gx; Y[i] = gy;
        live++;
        const f = AGE[i] / LIFE[i], hh = (height(gx, gy) + LIFT[i]) * MM, xm = gx * MM, ym = gy * MM;
        posA[o] = cx + R.x * xm + U.x * ym + N.x * hh;
        posA[o + 1] = cy + R.y * xm + U.y * ym + N.y * hh;
        posA[o + 2] = cz + R.z * xm + U.z * ym + N.z * hh;
        parA[2 * i] = SIZE[i] * MM;
        parA[2 * i + 1] = A0[i] * clamp01(AGE[i] / 0.04) * (1 - f) * (1 - f) * clamp01((ed - EDGE) / FADE); // fades with age and near the rim
      }
    }

    // ---- surface: impact shadow bands and the faint dent under the thumb
    let ringsOn = false;
    for (let i = 0; i < IMPACTS; i++) {
      const r = rings[i], age = clock - r.t0, v4 = su.uDustRing.value[i];
      if (age >= r.life) { v4.w = 0; continue; }
      const rad = fr * 0.6 + (r.v / r.k) * (1 - Math.exp(-r.k * age));
      v4.set(r.x / padMm + 0.5, r.y / padMm + 0.5, rad, r.s * (1 - age / r.life) ** 1.5);
      ringsOn = true;
    }
    const dentWant = touching ? 0.05 + 0.12 * q : 0;
    const dentMoving = Math.abs(dentWant - dent) > 0.002;
    dent = approach(dent, dentWant, dt, 0.08);
    su.uDustDent.value.set(fx / padMm + 0.5, fy / padMm + 0.5, fr * 0.8, dent);

    su.uDustOn.value = live > 0 || ringsOn || dent > 0.002 ? 1 : 0;
    pts.visible = live > 0;
    if (live > 0) {
      gMat.uniforms.uViewH.value = renderer.getDrawingBufferSize(dbs).y;
      geo.attributes.position.needsUpdate = true;
      geo.attributes.aP.needsUpdate = true;
    }
    return live > 0 || airOn || ringsOn || dentMoving;
  }

  return {
    step,
    /** Mist colour (any CSS colour, sRGB). */
    setColor(css) { try { gMat.uniforms.uColor.value.set(css); } catch {} },
  };
}
