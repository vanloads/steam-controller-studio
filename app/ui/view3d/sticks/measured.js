// Stick feel "Measured": pivot depth and tilt taken from clearance checks on Valve's full-resolution
// shell CAD.
//
// - Pivot 8.5 mm under the shell, 24° round gate. That is the pair where the two limits the shell
//   sets meet: the shaft just clears the edge of the opening (r 9.51) and the cap's rim just clears
//   the shell around it, each with ~0.45 mm to spare in every direction.
// - Tilt is proportional to deflection; light, frame-rate-independent smoothing (dt is seconds).
// - Click pushes the stick in along its own (tilted) axis. Pushing in at full tilt would sink the
//   cap's rim into the shell (by 0.47 mm at 1 mm travel), so while pressed the tilt eases back to
//   the measured limit for that press depth (PRESS_LIMIT).
// - The flat skirt that closes the opening in the CAD is skinned instead of swung rigidly: its rim
//   stays on the shell edge and it bends toward the shaft, like the dome of a real stick module. A
//   rigid skirt pulls up to 4.8 mm off the opening edge on the trailing side, leaving a see-through
//   crescent (the model is single-sided). The original vertices are restored when another feel
//   takes over.
//
// ---- Stick-feel module contract (measured.js and spring.js follow it; controller3d.js STICK_FEELS lists them) ----
// export const meta = { id, name, summary }
// export function create(ctx) -> { update(input, dt) -> boolean }   // true while still animating
//   ctx.THREE            three.js namespace
//   ctx.pivot            THREE.Group at the gimbal centre; rotate it (quaternion) to tilt the stick
//   ctx.mesh             the shaft + cap mesh, child of pivot; translate along local +Z to click
//   ctx.rest             THREE.Vector3, the mesh's rest position inside pivot
//   ctx.maxTilt          radians (model default 20°)
//   ctx.travel           metres of click travel (model default 0.001)
//   ctx.side             "left" | "right"
//   ctx.geom             measured shape in mm, see controller3d.js (shaftR, capR, capTop, ringR, ...)
//   ctx.setPivotDepth(mm)  move the gimbal centre to `mm` below the shell surface (keeps the mesh put)
// input = { x, y, pressed, touched, at }   x/y in -1..1 (+x right, +y up), at = performance.now()
//         of the reading (readings arrive ~264/s while moving, 1/512 resolution).
// Units: scene is in metres; +Z points out of the controller's face toward the viewer.

export const meta = {
  id: "measured",
  name: "Measured",
  summary: "Moves like the real stick: the pivot point and how far it tilts come from Valve's own 3D files.",
};

const PIVOT_MM = 8.5;
const MAX_TILT_DEG = 24;
const TILT_TAU = 0.03;   // s, light smoothing of the readings (they arrive ~264/s)
const PRESS_TAU = 0.02;  // s
// Largest tilt (deg) that keeps the cap 0.15 mm off the shell with the stick pressed in by `mm`.
const PRESS_LIMIT = [[0, 25.35], [0.25, 24.28], [0.5, 23.19], [0.75, 21.49], [1.0, 19.46]];
const KNEE_DEG = 1.5;    // the press limit is approached smoothly over this range
// Skirt skinning: below SKIRT_H mm above the shell the mesh is fillet + flat skirt; it follows the
// stick fully at the shaft (r 4.75 mm) and not at all at its rim (r 9.45 mm), linearly in between
// (checked fold-free up to this tilt and pivot: min du/dr 0.24).
const SKIRT_H = 0.8, SKIRT_R0 = 4.75, SKIRT_R1 = 9.45;

const DEG = Math.PI / 180;

function pressLimit(mm) {
  const t = PRESS_LIMIT;
  if (mm <= t[0][0]) return t[0][1];
  for (let i = 1; i < t.length; i++) {
    if (mm <= t[i][0]) {
      const f = (mm - t[i - 1][0]) / (t[i][0] - t[i - 1][0]);
      return t[i - 1][1] + f * (t[i][1] - t[i - 1][1]);
    }
  }
  const a = t.at(-2), b = t.at(-1);
  return b[1] + ((mm - b[0]) * (b[1] - a[1])) / (b[0] - a[0]);
}

// Identity below `lim - knee`, then bends smoothly (C1) toward `lim` without reaching it.
function softLimit(x, lim, knee) {
  const s = lim - knee;
  return x <= s ? x : lim - knee * Math.exp(-(x - s) / knee);
}

export function create(ctx) {
  const { THREE, pivot, mesh, travel } = ctx;
  ctx.setPivotDepth(PIVOT_MM);
  const rest = ctx.rest.clone();
  const maxTilt = MAX_TILT_DEG * DEG;

  const cur = new THREE.Vector2();
  const target = new THREE.Vector2();
  const axis = new THREE.Vector3();
  let down = 0;
  let first = true;

  const skirt = makeSkirt(THREE, mesh, rest, PIVOT_MM / 1000);
  const api = {
    update(input, dt) {
      dt = Number.isFinite(dt) && dt > 0 ? dt : 1 / 60;
      target.set(input.x || 0, input.y || 0);
      const m = target.length();
      if (m > 1) target.divideScalar(m); // round gate
      if (first) { cur.copy(target); first = false; }
      cur.lerp(target, 1 - Math.exp(-dt / TILT_TAU));
      const pressed = input.pressed ? 1 : 0;
      down += (pressed - down) * (1 - Math.exp(-dt / PRESS_TAU));
      if (Math.abs(pressed - down) < 1e-3) down = pressed;
      if (cur.distanceTo(target) < 1e-4) cur.copy(target);

      const pressMm = travel * down * 1000;
      const mag = Math.min(1, cur.length());
      let tilt = maxTilt * mag;
      if (pressMm > 0) tilt = Math.min(tilt, softLimit(tilt / DEG, pressLimit(pressMm), KNEE_DEG) * DEG);
      if (mag > 1e-5 && tilt > 1e-6) {
        axis.set(-cur.y, cur.x, 0).normalize();
        pivot.quaternion.setFromAxisAngle(axis, tilt);
      } else {
        tilt = 0;
        pivot.quaternion.identity();
      }
      mesh.position.copy(rest);
      mesh.position.z -= travel * down;
      skirt?.pose(axis, tilt, travel * down);
      return !cur.equals(target) || down !== pressed;
    },
  };
  skirt?.watch(api);
  return api;
}

// The fillet + flat skirt at the bottom of the stick mesh, bent per frame (see header comment).
function makeSkirt(THREE, mesh, rest, depthM) {
  const geo = mesh.geometry;
  const pos = geo?.attributes?.position, nrm = geo?.attributes?.normal;
  // The math below assumes the mesh only has a translation inside the pivot (true for the model).
  if (!pos || !mesh.quaternion.equals(new THREE.Quaternion()) || !mesh.scale.equals(new THREE.Vector3(1, 1, 1))) return null;
  // Keep the model's own vertices once per geometry, so switching feels back and forth is clean.
  const ud = geo.userData;
  if (!ud.pristine) ud.pristine = { pos: pos.array.slice(), nrm: nrm ? nrm.array.slice() : null };
  const P0 = ud.pristine.pos, N0 = ud.pristine.nrm;
  const idx = [], wts = [];
  for (let i = 0; i < pos.count; i++) {
    const x = P0[3 * i] + rest.x, y = P0[3 * i + 1] + rest.y, z = P0[3 * i + 2] + rest.z;
    const hMm = (z - depthM) * 1000, rMm = Math.hypot(x, y) * 1000;
    if (hMm > SKIRT_H || rMm < SKIRT_R0 - 0.3) continue;
    idx.push(i);
    wts.push(Math.min(1, Math.max(0, (SKIRT_R1 - rMm) / (SKIRT_R1 - SKIRT_R0))));
  }
  if (!idx.length) return null;
  let bent = true; // an earlier instance may have left it bent: the first pose at rest restores it

  function restore() {
    for (const i of idx) {
      for (let k = 0; k < 3; k++) {
        pos.array[3 * i + k] = P0[3 * i + k];
        if (N0) nrm.array[3 * i + k] = N0[3 * i + k];
      }
    }
    pos.needsUpdate = true;
    if (N0) nrm.needsUpdate = true;
    bent = false;
  }

  return {
    // Turn each skirt vertex back by (1 - w) * tilt about the pivot so that, after the pivot's
    // own rotation, it has turned by only w * tilt; the press is shared out by w the same way.
    pose(axis, tilt, pressM) {
      if (tilt === 0 && pressM === 0) { if (bent) restore(); return; }
      const kx = axis.x, ky = axis.y; // axis.z is 0
      const pa = pos.array, na = nrm?.array;
      for (let j = 0; j < idx.length; j++) {
        const i = idx[j], w = wts[j];
        const a = -(1 - w) * tilt, c = Math.cos(a), s = Math.sin(a);
        // point in the pivot frame, pressed in by w of the travel
        const px = P0[3 * i] + rest.x, py = P0[3 * i + 1] + rest.y, pz = P0[3 * i + 2] + rest.z - w * pressM;
        const d = kx * px + ky * py;
        // Rodrigues with k = (kx, ky, 0): p c + (k x p) s + k (k.p)(1 - c)
        pa[3 * i] = px * c + ky * pz * s + kx * d * (1 - c) - rest.x;
        pa[3 * i + 1] = py * c - kx * pz * s + ky * d * (1 - c) - rest.y;
        pa[3 * i + 2] = pz * c + (kx * py - ky * px) * s - rest.z + pressM;
        if (na) {
          const nx = N0[3 * i], ny = N0[3 * i + 1], nz = N0[3 * i + 2];
          const dn = kx * nx + ky * ny;
          na[3 * i] = nx * c + ky * nz * s + kx * dn * (1 - c);
          na[3 * i + 1] = ny * c - kx * nz * s + ky * dn * (1 - c);
          na[3 * i + 2] = nz * c + (kx * ny - ky * nx) * s;
        }
      }
      pos.needsUpdate = true;
      if (na) nrm.needsUpdate = true;
      bent = true;
    },
    // Once another feel owns the stick, put the model's vertices back and draw one more frame.
    // One hook per mesh, installed once; it serves whichever Measured instance is the latest.
    watch(api) {
      mesh.userData.measuredSkirt = { api, skirt: this };
      if (mesh.userData.measuredHook) return;
      mesh.userData.measuredHook = true;
      const prev = mesh.onBeforeRender;
      mesh.onBeforeRender = function (renderer, scene, camera, ...more) {
        const own = mesh.userData.measuredSkirt;
        if (own && own.skirt.bent && mesh.parent?.userData.motion !== own.api) {
          own.skirt.restore();
          requestAnimationFrame(() => renderer.render(scene, camera));
        }
        return prev.call(this, renderer, scene, camera, ...more);
      };
    },
    get bent() { return bent; },
    restore,
  };
}
