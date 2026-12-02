// Press physics for the controller model, from each node's extras.motion. The thumbsticks are not
// driven here: the stick-feel plugins in sticks/ move them, so gimbal parts are skipped.
//
// export function createMotion(THREE, root) -> {
//   parts: [{ name, type, motion, object }],  // every node with a translate / hinge / rock extras.motion
//   set(name, value),                         // translate/hinge: 0..1 pressed; rock: {x, y, pressed}
//   update(dt) -> boolean,                    // eases toward targets; true while animating (dt in seconds)
// }
//
// Frame: everything in node extras is in the frame of `root` (metres, Y up, +Z toward the viewer),
// so root itself may be moved, turned or scaled freely by the viewer.
//
// Scene graph per part (built once, world pose at rest unchanged):
//   parent -> "<name>.anchor" (static; root axes, origin at the motion's point)
//               -> "<name>.pivot" (animated; identity at rest) -> the part
//               -> "<name>.skirt" (static: the socket wall that lines the gap, fixed in the shell)

const DEG = Math.PI / 180;

// ---- feel (all times in seconds, rates in rad/s) ------------------------------------------------
// Digital parts follow a damped spring solved in closed form, so the motion is the same at any
// frame rate. Pressing is critically damped (a finger pushes the part onto its stop: no bounce);
// releasing is under-damped (the return spring throws the part back and it overshoots a little).
const PRESS = { w: 150, z: 1 };     // 95 % of the travel after 32 ms
const RELEASE = { w: 70, z: 0.6 };  // back at rest after 40 ms, 9.5 % overshoot at 56 ms, settled ~150 ms
const ANALOG = { w: 260, z: 1 };    // triggers: ~8 ms behind a moving finger, 95 % of a step in 18 ms
const SETTLE_X = 2e-3, SETTLE_V = 0.2; // snap when this close (fraction of full travel, and per second)

const num = (v, d = 0) => (Number.isFinite(+v) ? +v : d);
const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));
const isVec3 = (a) => Array.isArray(a) && a.length >= 3 && a.slice(0, 3).every((n) => Number.isFinite(n));
const same = (a) => a;

// One spring-driven scalar. x is the position, g the target, v the velocity.
class Channel {
  constructor(analog) { this.analog = analog; this.x = 0; this.v = 0; this.g = 0; this.k = analog ? ANALOG : PRESS; }
  // `mag` orders targets by "how pressed" (identity for 0..1 values, |x| for the D-pad arms).
  aim(g, mag = same) {
    if (g === this.g) return;
    if (!this.analog) this.k = mag(g) > mag(this.g) ? PRESS : RELEASE;
    this.g = g;
  }
  get busy() { return this.x !== this.g || this.v !== 0; }
  // Exact solution of x'' + 2 z w x' + w^2 (x - g) = 0 over dt.
  step(dt) {
    if (!this.busy) return false;
    const { w, z } = this.k;
    const y0 = this.x - this.g, v0 = this.v;
    let y, v;
    if (z < 1) {
      const wd = w * Math.sqrt(1 - z * z), e = Math.exp(-z * w * dt);
      const c = Math.cos(wd * dt), s = Math.sin(wd * dt);
      y = e * (y0 * c + ((v0 + z * w * y0) / wd) * s);
      v = e * (v0 * c - ((z * w * v0 + w * w * y0) / wd) * s);
    } else {
      const e = Math.exp(-w * dt), b = v0 + w * y0;
      y = e * (y0 + b * dt);
      v = e * (v0 - w * b * dt);
    }
    if (Math.abs(y) < SETTLE_X && Math.abs(v) < SETTLE_V) { y = 0; v = 0; }
    this.x = this.g + y;
    this.v = v;
    return true;
  }
}

export function createMotion(THREE, root) {
  const parts = [];
  const byName = new Map(); // part name -> driver
  const makers = { __proto__: null, translate, hinge, rock };

  // Collect first: re-parenting during traverse() would skip siblings.
  const found = [];
  root.traverse((o) => {
    const m = o.userData?.motion;
    if (o !== root && o.parent && m && typeof m === "object" && !byName.has(o.name)) {
      const drv = makers[m.type]?.(o, m);
      if (drv) { found.push([o, m, drv]); byName.set(o.name, drv); }
    }
  });
  root.updateMatrixWorld(true);
  const mat4 = new THREE.Matrix4();
  for (const [o, m, drv] of found) {
    const parent = o.parent;
    const anchor = new THREE.Group();
    anchor.name = `${o.name}.anchor`;
    // anchor = root's axes seen from the part's parent, moved to the motion's point
    mat4.copy(parent.matrixWorld).invert().multiply(root.matrixWorld)
      .multiply(new THREE.Matrix4().makeTranslation(drv.point.x, drv.point.y, drv.point.z))
      .decompose(anchor.position, anchor.quaternion, anchor.scale);
    parent.add(anchor);
    anchor.updateMatrixWorld(true);
    const pivot = new THREE.Group();
    pivot.name = `${o.name}.pivot`;
    anchor.add(pivot);
    pivot.updateMatrixWorld(true);
    // Skirts stay with the shell: they are the socket wall the part slides along.
    for (const s of o.children.filter(isSkirt)) anchor.attach(s);
    pivot.attach(o);
    drv.bind(pivot);
    parts.push({ name: o.name, type: m.type, motion: m, object: o });
  }

  return {
    parts,
    set(name, value) { byName.get(name)?.set(value); },
    update(dt) {
      dt = Number.isFinite(dt) && dt >= 0 ? Math.max(dt, 1e-6) : 1 / 60;
      let moving = false;
      for (const d of byName.values()) if (d.update(dt)) moving = true;
      return moving;
    },
  };

  // ---- one driver per motion type: { point, bind(pivot), set(value), update(dt) } ----

  function scalarDriver(point, analog, pose) {
    const ch = new Channel(analog);
    let pivot = null;
    return {
      point,
      bind(p) { pivot = p; },
      set(v) {
        // A digital part can't go below its rest stop on command; an analog one can't go past its ends.
        ch.aim(clamp(typeof v === "object" && v ? num(v.value ?? v.pressed) : num(v), 0, 1));
      },
      update(dt) {
        if (!ch.step(dt)) return false;
        if (ch.x > 1) { ch.x = 1; if (ch.v > 0) ch.v = 0; } // bottom stop
        pose(pivot, ch.x);
        return true;
      },
    };
  }

  function translate(o, m) {
    if (!isVec3(m.axis)) return null;
    const step = new THREE.Vector3().fromArray(m.axis);
    if (step.lengthSq() < 1e-12) return null;
    step.normalize().multiplyScalar(num(m.travelMm) / 1000);
    return scalarDriver(new THREE.Vector3(), m.analog === true, (pivot, x) => pivot.position.copy(step).multiplyScalar(x));
  }

  function hinge(o, m) {
    if (!isVec3(m.axis) || !isVec3(m.point)) return null;
    const axis = new THREE.Vector3().fromArray(m.axis);
    if (axis.lengthSq() < 1e-12) return null;
    axis.normalize();
    const max = num(m.maxDeg) * DEG;
    // Triggers are read as an analog value and must follow it tightly; bumpers are switches.
    const analog = typeof m.analog === "boolean" ? m.analog : Math.abs(num(m.maxDeg)) >= 10 || /^[lr]t$/i.test(o.name);
    return scalarDriver(new THREE.Vector3().fromArray(m.point), analog, (pivot, x) => pivot.quaternion.setFromAxisAngle(axis, max * x));
  }

  // D-pad: one rigid cross on a centre pivot. Each pressed arm dips by maxDeg (so a diagonal tilts
  // by sqrt(2) x maxDeg about the diagonal: both switches reach their full travel, as on a real pad);
  // pressed straight in, the whole cross sinks by centreTravelMm.
  function rock(o, m) {
    if (!isVec3(m.point)) return null;
    const up = new THREE.Vector3().fromArray(isVec3(m.arms?.up) ? m.arms.up : [0, 1, 0]).normalize();
    const right = new THREE.Vector3().fromArray(isVec3(m.arms?.right) ? m.arms.right : [1, 0, 0]).normalize();
    // outward normal of the pad: opposite the press axis if the model gives one, else right x up
    const n = isVec3(m.axis) ? new THREE.Vector3().fromArray(m.axis).negate() : new THREE.Vector3().crossVectors(right, up);
    if (n.lengthSq() < 1e-12) return null;
    n.normalize();
    // turning about (n x arm) moves that arm's tip along -n
    const wUp = new THREE.Vector3().crossVectors(n, up), wRight = new THREE.Vector3().crossVectors(n, right);
    const max = num(m.maxDeg) * DEG, sink = num(m.centreTravelMm) / 1000;
    const cx = new Channel(false), cy = new Channel(false), cz = new Channel(false);
    const w = new THREE.Vector3();
    let pivot = null;
    function pose() {
      w.copy(wRight).multiplyScalar(cx.x).addScaledVector(wUp, cy.x);
      const a = w.length() * max;
      if (a > 1e-9) pivot.quaternion.setFromAxisAngle(w.normalize(), a); else pivot.quaternion.identity();
      pivot.position.copy(n).multiplyScalar(-sink * Math.min(1, cz.x));
    }
    return {
      point: new THREE.Vector3().fromArray(m.point),
      bind(p) { pivot = p; },
      set(v) {
        let x = 0, y = 0, c = 0;
        if (v && typeof v === "object") {
          x = num(v.x) + (v.right ? 1 : 0) - (v.left ? 1 : 0);
          y = num(v.y) + (v.up ? 1 : 0) - (v.down ? 1 : 0);
          c = v.pressed === true ? 1 : num(v.pressed);
          // opposite arms held together: the cross can't tilt both ways, it goes straight in
          if ((v.up && v.down) || (v.left && v.right)) c = 1;
        } else c = v === true ? 1 : num(v);
        cx.aim(clamp(x, -1, 1), Math.abs);
        cy.aim(clamp(y, -1, 1), Math.abs);
        cz.aim(clamp(c, 0, 1));
      },
      update(dt) {
        const a = cx.step(dt), b = cy.step(dt), c = cz.step(dt);
        if (!(a || b || c)) return false;
        pose();
        return true;
      },
    };
  }

  function isSkirt(c) {
    // GLTFLoader strips the dot from node names ("A.skirt" -> "Askirt"); the extras survive.
    return c.userData?.skirt === true || /[._ ]skirt$/i.test(c.name) || (c.name === `${c.parent?.name}skirt`);
  }
}
