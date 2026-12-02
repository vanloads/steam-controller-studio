// Stick feel "Spring": the stick is a small mass on a centring spring that the thumb drives.
//
// Pipeline per frame (all of it in real seconds, so 60 Hz and 165 Hz look the same):
//   reading --> soft centre deadzone --> 1-euro filter (Casiez et al. 2012) --> "thumb target"
//   thumb target --> stiff critically-damped follower with velocity feed-forward (tracks with
//   ~1-2 ms lag, smooths bunched readings, never carried past the latest real reading)
//   release detected (reading jumps back to centre fast) --> follower swaps to the softer,
//   slightly under-damped return spring: the cap swings home, crossing centre at ~45 ms with a
//   2-4% overshoot, settled within ~70 ms.
//   click --> dome spring that slams into a hard stop (0.8 mm) in ~10 ms: the tactile "snap".
// Contract: see sticks/measured.js.

export const meta = {
  id: "spring",
  name: "Spring",
  summary: "Follows your thumb tightly; on release the stick springs back to centre with a tiny overshoot.",
};

// ---- tuning ----
const TAU = Math.PI * 2;
const DEADZONE = 0.02;          // inner radius treated as exact centre (kills rest noise, < 0.4° of tilt)
const SAMPLE_DT = 1 / 264;      // nominal device period; floor for the time between readings
const STALE = 0.012;            // s without a reading -> the stick is being held still
const EURO = { minCutoff: 1.5, beta: 5, dCutoff: 20 }; // Hz, Hz per (unit/s), Hz
// Thumb follower: critically damped, plus velocity feed-forward that fades in between
// feedFrom..feedFull units/s and fades out feedFade s after readings stop.
const HOLD = { w: TAU * 40, zeta: 1.0, feed: 1, feedFade: 0.006, feedFrom: 1, feedFull: 3 };
const RETURN = { w: TAU * 11.5, zeta: 0.7 };          // release spring: 11.5 Hz, 4.6% ideal overshoot
const RELEASE_NEAR = 0.2;       // a release lands within this radius of centre...
const RELEASE_DROP = 0.3;       // ...after falling at least this far...
const RELEASE_RATE = 8;         // ...at least this fast (units/s); a thumb easing back is ~1-4 u/s
const REGRAB = 0.3;             // a reading this far out during a return means the thumb took over
const SUBSTEP = 0.0005;         // s, fixed integration step (semi-implicit Euler)
const CLICK = { travelMax: 0.0008, down: { w: TAU * 25, zeta: 0.35, drive: 1.35, bounce: 0.12 },
                up: { w: TAU * 20, zeta: 0.4, drive: -0.25, bounce: 0.1 } };

const alpha = (cutoff, dt) => 1 / (1 + 1 / (TAU * cutoff * dt));

export function create(ctx) {
  const { THREE, pivot, mesh, rest, maxTilt } = ctx;
  const travel = Math.min(ctx.travel, CLICK.travelMax);
  const axis = new THREE.Vector3();

  // Displayed stick position (unit disc) and velocity.
  let px = 0, py = 0, vx = 0, vy = 0;
  // 1-euro filter state.
  let fx = 0, fy = 0, dx = 0, dy = 0, primed = false;
  // Reading bookkeeping.
  let lastAt = null, rawX = 0, rawY = 0, sinceReading = 0;
  let mode = "hold"; // "hold" | "return"
  // Click: d = 0 (up) .. 1 (bottomed out), normalised travel.
  let d = 0, dv = 0;

  function euroReset(x, y) { fx = x; fy = y; dx = 0; dy = 0; primed = true; }
  function euro(x, y, dt) {
    if (!primed) return euroReset(x, y);
    const ad = alpha(EURO.dCutoff, dt);
    dx += ad * ((x - fx) / dt - dx);
    dy += ad * ((y - fy) / dt - dy);
    const a = alpha(EURO.minCutoff + EURO.beta * Math.hypot(dx, dy), dt);
    fx += a * (x - fx);
    fy += a * (y - fy);
  }

  function onReading(x, y, rdt) {
    const rNew = Math.hypot(x, y);
    const rWas = Math.max(Math.hypot(rawX, rawY), Math.hypot(px, py));
    const fell = rWas - rNew;
    if (mode === "hold" && rNew < RELEASE_NEAR && fell > RELEASE_DROP && fell / rdt > RELEASE_RATE) {
      mode = "return";
      // The return is powered by the spring alone, so the cap can't already be moving faster
      // than that spring would move it from here (peak speed of its step response ~0.46·w·r).
      // Without this, follower velocity picked up from the first in-flight reading would add
      // to the spring and fling the cap far past centre.
      const vMax = 0.46 * RETURN.w * Math.hypot(px, py), v = Math.hypot(vx, vy);
      if (v > vMax) { vx *= vMax / v; vy *= vMax / v; }
    } else if (mode === "return" && rNew > REGRAB) {
      mode = "hold";
      euroReset(px, py);
    }
    if (mode === "hold") euro(x, y, rdt);
    else euroReset(x, y);
    rawX = x; rawY = y;
  }

  function stepStick(h) {
    const tx = mode === "hold" ? fx : rawX, ty = mode === "hold" ? fy : rawY;
    const hold = mode === "hold";
    const { w, zeta } = hold ? HOLD : RETURN;
    const k = w * w, c = 2 * zeta * w;
    // While held, damp toward the filter's own velocity instead of zero: a ramp is then
    // followed with no steady lag (the target velocity is the 1-euro derivative estimate).
    // The feed fades within a few ms once readings stop, so a stop doesn't coast past.
    // It also switches off once the cap has caught up with the latest real reading, so the
    // feed can never carry the cap past where the thumb actually is.
    const ahead = (px - rawX) * dx + (py - rawY) * dy > 0;
    // And it only engages above walking-pace speeds (HOLD.feedFrom..feedFull units/s): below
    // that the follower's own ~8 ms lag is invisible, and the derivative is mostly sensor noise.
    const speed = Math.hypot(dx, dy);
    const gate = Math.min(1, Math.max(0, (speed - HOLD.feedFrom) / (HOLD.feedFull - HOLD.feedFrom)));
    const feed = hold && !ahead ? HOLD.feed * gate * Math.exp(-sinceReading / HOLD.feedFade) : 0;
    const tvx = feed * dx, tvy = feed * dy;
    vx += (k * (tx - px) + c * (tvx - vx)) * h;
    vy += (k * (ty - py) + c * (tvy - vy)) * h;
    px += vx * h;
    py += vy * h;
  }

  function stepClick(h, pressed) {
    const p = pressed ? CLICK.down : CLICK.up;
    // Resting on the stop it is being driven into: stay pinned (no micro-chatter).
    if ((pressed && d >= 1 && dv >= 0) || (!pressed && d <= 0 && dv <= 0)) { d = pressed ? 1 : 0; dv = 0; return; }
    dv += (p.w * p.w * (p.drive - d) - 2 * p.zeta * p.w * dv) * h;
    d += dv * h;
    // Hard stops: the dome bottoms out at 1, the cap's top stop is 0. Small rebound off each.
    if (d > 1) { d = 1; dv = Math.abs(dv) * p.bounce < 2 ? 0 : -dv * p.bounce; }
    if (d < 0) { d = 0; dv = Math.abs(dv) * p.bounce < 2 ? 0 : -dv * p.bounce; }
  }

  return {
    update(input, dt) {
      dt = Math.max(0, dt || 0);
      // Round gate + soft centre deadzone, rescaled so full deflection is still 1.
      let x = input.x || 0, y = input.y || 0;
      const rIn = Math.hypot(x, y);
      if (rIn <= DEADZONE) x = y = 0;
      else { const k = Math.min(1, (rIn - DEADZONE) / (1 - DEADZONE)) / rIn; x *= k; y *= k; }
      // A new reading: its timestamp moved (or the value changed, if there is no timestamp).
      const at = Number.isFinite(input.at) ? input.at : null;
      const fresh = (at != null && at !== lastAt) || x !== rawX || y !== rawY;
      if (fresh) {
        // Time between readings from their own timestamps, so bunched or paused delivery
        // doesn't distort the filter. Floored at the device period (a bunch arrives in the
        // same ms) and capped at 33 ms (after a pause the change happened within ~1 frame).
        const rdt = at == null || lastAt == null ? Math.max(SAMPLE_DT, dt)
          : Math.min(1 / 30, Math.max(SAMPLE_DT, (at - lastAt) / 1000));
        lastAt = at;
        sinceReading = 0;
        onReading(x, y, rdt);
      } else {
        sinceReading += dt;
        // Readings stop while the stick is still: keep feeding the held value so the
        // filter settles on it instead of freezing slightly short.
        if (sinceReading > STALE && mode === "hold" && dt > 0) euro(rawX, rawY, dt);
      }

      for (let left = dt; left > 1e-9; left -= SUBSTEP) {
        const h = Math.min(SUBSTEP, left);
        stepStick(h);
        stepClick(h, !!input.pressed);
      }

      if (mode === "return" && Math.hypot(px - rawX, py - rawY) < 1e-3 && Math.hypot(vx, vy) < 0.02) {
        mode = "hold";
        euroReset(rawX, rawY);
      }

      const r = Math.hypot(px, py);
      if (r > 1e-5) {
        axis.set(-py, px, 0).normalize();
        pivot.quaternion.setFromAxisAngle(axis, maxTilt * Math.min(1, r));
      } else pivot.quaternion.identity();
      mesh.position.copy(rest).z -= travel * d;

      const tx = mode === "hold" ? fx : rawX, ty = mode === "hold" ? fy : rawY;
      const stickBusy = Math.hypot(px - tx, py - ty) > 2e-4 || Math.hypot(vx, vy) > 2e-3
        || Math.hypot(fx - rawX, fy - rawY) > 2e-4;
      const clickBusy = Math.abs(d - (input.pressed ? 1 : 0)) > 1e-3 || Math.abs(dv) > 1e-3;
      if (!stickBusy) { px = tx; py = ty; vx = vy = 0; } // park exactly: no sub-pixel creep at rest
      return stickBusy || clickBusy;
    },
  };
}
