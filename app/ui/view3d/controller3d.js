// 3D controller view (three.js), built from Valve's official Steam Controller CAD
// (CC BY-NC-SA 4.0). models/steam_controller.glb has one mesh per input, extras.motion on every
// input, fixed "<part>.skirt" socket walls, D-pad `_ARM` ids and decal UVs.
//
// Loaded by boot.js when the window is first shown (not at a tray start).
// API on window.Controller3D (classic scripts can use it once "controller3d-ready" fires; the
// capture tools and the demo reel script it too):
//   update(states)  states: { [buttonId]: { pressed, touched, selected, actsAs, bound, game, label } }
//                   game: changed for the game the Controller page is scoped to (a steady tint + glow)
//   axes(a)         a: { lx, ly, rx, ry, lt, rt, lpx, lpy, rpx, rpy (pad fingers), lpz, rpz (pad pressure 0..1) } in -1..1 / 0..1, tilts the sticks, pulls triggers
//   onPick          set to fn(buttonId) for clicks on a button (D-pad: the arm under the cursor)
//   view(name)      "front" | "back" | "top": turns the model to that view
//   skin(s)         s: { shell, buttons, finish }: your own plain colours
//   design(id)      put on a design or colour preset (designs.js DESIGNS), null = keep its colours as your own
//   labels(l)       button labels: null or { extended }
//   steamLogo(on)   Valve's Steam logo on the Steam button of every look (true, the default) or of none
//   look()          what's on now: { spec, labels, steamLogo, decals } (the Skin Maker bakes this)
//   decals()        the decal engine (decals.js), once the model has loaded
//   placeDecal(id)  wait for a click on the model to place decal `id`
//   openSkinSheet(id?)  open the Skin sheet with decal `id` selected (the Skin Maker uses it)
//   pose(p)         controller pose from the gyro (features/pose.rs): { q: [w, x, y, z], still, flat }
//   camera          { follow, assist } smart camera settings; setCamera(patch); recentre()
//   stickFeels() / stickFeel / setStickFeel(id)   the stick motions offered in Settings
//   quality / setQuality(level)   3D quality: "high" | "balanced" | "low", or null for automatic
//   gpu             { released, rebuildMs, stillUsed, release() }: the GPU release while unused
// Decals are edited directly on the model while the Skin sheet is open (drag, turn handle, corner
// size, wheel, arrows; see "decal direct manipulation" at the end of this file).
// Lighting and the render pipeline (HDR, bloom, AO, soft shadow, status LED).
// Events: "controller3d-ready", "studio:look" (the look or its decals changed), "studio:skin"
// (seed colour for the app theme), "studio:stick-feel", "studio:quality3d".
//
// Motion: buttons, pads, paddles, bumpers, triggers and the D-pad move with motion.js (press
// physics from the model's extras). The sticks move with the stick-feel plugins in sticks/
// ("measured" native, "spring" as the alternative in Settings).
// Look: designs.js paints everything (designs, colour presets, your own colours, button labels),
// decals.js draws placed pictures and text. Saved through features/skins.rs (load_skin /
// save_skin) as skin.json, see saveSkin() for the format and loadSkin() for the migration.
import * as THREE from "three";
import { MODEL_URL as MODEL, modelLoader } from "./model.js";
import { RectAreaLightUniformsLib } from "three/addons/lights/RectAreaLightUniformsLib.js";
import { createMotion } from "./motion.js";
import {
  installDesignShader, createDesigns, setDesignRoot, customSpec, normalizeHex, releaseSharedTextures,
  DESIGNS, PRESETS, PARTS as PART_ORDER, PART_LABELS, PLAIN_FINISH, MODEL_CREDIT,
} from "./designs.js";
import { installDecalShader, createDecals, decalTexture } from "./decals.js";
import { createWisp } from "./wisp.js";
import { earlyLed } from "./boot.js";

// Mesh name in the model -> button ids it represents. First id is what a click picks.
const PARTS = {
  L3: ["L3", "LeftStickTouch"],
  R3: ["R3", "RightStickTouch"],
  LeftPad: ["LeftPadClick", "LeftPadTouch"],
  RightPad: ["RightPadClick", "RightPadTouch"],
  Lt: ["LeftTriggerClick"],
  Rt: ["RightTriggerClick"],
  Dpad: ["DpadUp", "DpadRight", "DpadDown", "DpadLeft"],
};
const partIds = (name) => PARTS[name] ?? [name];
// `_ARM` vertex attribute on the one-piece D-pad: 0 hub, 1 up, 2 right, 3 down, 4 left.
const ARM_IDS = [null, "DpadUp", "DpadRight", "DpadDown", "DpadLeft"];
const SOCKET = 0x09080c; // near-black for socket walls and the shell's inside

const invoke = (cmd, args) => window.__TAURI__?.core?.invoke(cmd, args) ?? Promise.reject(new Error("no Tauri"));
const store = {
  get(k) { try { return localStorage.getItem(k); } catch { return null; } },
  set(k, v) { try { localStorage.setItem(k, v); } catch {} },
};
const css = (n) => getComputedStyle(document.documentElement).getPropertyValue(n).trim();
// Highlight colours come from the theme roles (theme.js): SteamOS light/Steam blue + green, or
// Material primary purple, tertiary pink, success green.
const COLOR = { pressed: new THREE.Color(), selected: new THREE.Color(), actsAs: new THREE.Color(), touched: new THREE.Color(), wisp: new THREE.Color(), game: new THREE.Color() };
function themeColors() {
  COLOR.pressed.set(css("--md-tertiary") || "#efb8c8");
  COLOR.selected.set(css("--md-primary") || "#d0bcff");
  COLOR.actsAs.set(css("--md-success") || "#8fd8a6");
  COLOR.touched.set(css("--md-secondary") || "#ccc2dc");
  // Changed for this game (a steady tint; actsAs, the same role, only shows while a button is
  // held). The list and the banner use it too (--game-accent in style.css).
  COLOR.game.set(css("--md-success") || "#8fd8a6");
  COLOR.wisp.set(css("--md-primary") || "#d0bcff").lerp(new THREE.Color(css("--md-tertiary") || "#efb8c8"), 0.5).lerp(new THREE.Color(0xffffff), 0.2);
}
themeColors();
window.addEventListener("studio:theme", () => { themeColors(); paint(); dirty = true; });

const host = document.getElementById("view3d");
// No MSAA on the canvas itself: every quality draws into its own 4-sample target and resolves that
// into the canvas (High and Balanced: the HDR target; Low: an RGBA8 one, see buildTargets()).
const renderer = new THREE.WebGLRenderer({ antialias: false, alpha: true }); // pixel ratio: applyQuality()
renderer.outputColorSpace = THREE.SRGBColorSpace;
host.prepend(renderer.domElement);

const scene = new THREE.Scene();
const camera = new THREE.PerspectiveCamera(32, 1, 0.01, 5);
camera.position.set(0, 0, 0.3); // the smart camera keeps it framed

// ---------- lighting ----------
// A product-shot rig. The camera never moves (the model turns in front of it), so the lights sit
// in camera space:
//   key    a soft overhead softbox above the front (RectAreaLight), plus the same softbox in the
//          environment, so clearcoat (which only sees the environment) gets the same reflection band.
//   env    procedural lightformers (key strip, two side strips, a back rim, a big front card, a floor bounce) on
//          a dark sweep, prefiltered with PMREM. Designs may swap in their own (designs.js).
//   rim / hemi / fill / kick   plain lights; designs.js sets their colours and intensities.
// `key` keeps the DirectionalLight interface designs.js drives (color, intensity in lux at the
// model): the area light's radiance is scaled so the irradiance at the model matches.
renderer.toneMapping = THREE.NeutralToneMapping; // Khronos PBR Neutral: true-to-colour product rendering
renderer.toneMappingExposure = 1.05;
RectAreaLightUniformsLib.init();
const KEY_DIR = new THREE.Vector3(0.1, 0.74, 0.66).normalize(); // ~48° above the front, a touch right
const KEY_DIST = 0.55, KEY_W = 0.56, KEY_H = 0.22;            // m: a big strip softbox
const keyArea = new THREE.RectAreaLight(0xffffff, 1, KEY_W, KEY_H);
keyArea.position.copy(KEY_DIR).multiplyScalar(KEY_DIST);
keyArea.lookAt(0, 0, 0);
scene.add(keyArea);
/** 1 / (projected solid angle of the key softbox seen from the model, facing it). */
const KEY_GAIN = (() => {
  const n = 24, c = keyArea.position, right = new THREE.Vector3(), up = new THREE.Vector3(), p = new THREE.Vector3();
  keyArea.updateMatrixWorld();
  right.setFromMatrixColumn(keyArea.matrixWorld, 0); up.setFromMatrixColumn(keyArea.matrixWorld, 1);
  let sum = 0;
  for (let i = 0; i < n; i++) for (let j = 0; j < n; j++) {
    p.copy(c).addScaledVector(right, ((i + 0.5) / n - 0.5) * KEY_W).addScaledVector(up, ((j + 0.5) / n - 0.5) * KEY_H);
    const r = p.length(), cosR = p.dot(KEY_DIR) / r, cosL = p.dot(KEY_DIR) / r; // the box faces the model
    sum += (cosR * cosL / (r * r)) * (KEY_W * KEY_H) / (n * n);
  }
  return 1 / sum;
})();
const key = {
  color: keyArea.color, _i: 0,
  get intensity() { return this._i; },
  set intensity(v) { this._i = v; keyArea.intensity = v * KEY_GAIN; },
};
key.intensity = 1.7;
let studioEnv = makeStudioEnv(); // render target; its texture is the view's environment (remade after a GPU release)
scene.environment = studioEnv.texture;
scene.environmentIntensity = 0.65;
const hemi = new THREE.HemisphereLight(0xf3ecff, 0x1a1724, 0.45);
scene.add(hemi);
const rim = new THREE.DirectionalLight(0xd0bcff, 0.8);
rim.position.set(-0.5, 0.2, -0.6);
scene.add(rim);
// Extra lights used only by designs (off otherwise); they follow the camera like the Model Lab rig.
const fill = new THREE.DirectionalLight(0xffffff, 0);
fill.position.set(-0.6, -0.2, 0.5);
const kick = new THREE.DirectionalLight(0xffffff, 0);
kick.position.set(0.9, 0.0, -0.3);
camera.add(fill, kick);
scene.add(camera);

/** Render the studio (below) into a PMREM environment, then drop everything used to make it. */
function makeStudioEnv() {
  const pmrem = new THREE.PMREMGenerator(renderer), studio = productStudio();
  const rt = pmrem.fromScene(studio, 0.02);
  pmrem.dispose();
  studio.traverse((o) => { o.geometry?.dispose(); o.material?.dispose(); });
  return rt;
}
/**
 * The view's own studio, rendered once into a PMREM environment: softboxes with feathered edges
 * (like diffusion fabric) on a dark sweep. HDR radiances, so chrome and clearcoat reflect a bright
 * band while rough plastic just gets a soft gradient. The key strip lines up with the area light.
 */
function productStudio() {
  const s = new THREE.Scene();
  const vs = "varying vec2 vUv; varying vec3 vDir; void main() { vUv = uv; vDir = normalize((modelMatrix * vec4(position, 1.0)).xyz); gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0); }";
  s.add(new THREE.Mesh(new THREE.SphereGeometry(10, 48, 24), new THREE.ShaderMaterial({
    side: THREE.BackSide, depthWrite: false, vertexShader: vs,
    // a dark sweep, a little lighter towards the top and the front
    fragmentShader: `varying vec2 vUv; varying vec3 vDir; void main() {
      float t = smoothstep(-0.5, 0.9, vDir.y) * (0.75 + 0.25 * smoothstep(-1.0, 1.0, vDir.z));
      gl_FragColor = vec4(mix(vec3(0.03, 0.03, 0.035), vec3(0.55, 0.55, 0.58), t), 1.0); }`,
  })));
  const box = (w, h, dir, dist, k, tint = [1, 1, 1], feather = 0.18) => {
    const m = new THREE.Mesh(new THREE.PlaneGeometry(w, h), new THREE.ShaderMaterial({
      side: THREE.DoubleSide, vertexShader: vs,
      uniforms: { uK: { value: new THREE.Vector3(...tint).multiplyScalar(k) }, uF: { value: new THREE.Vector2(feather * h / w, feather) } },
      fragmentShader: `uniform vec3 uK; uniform vec2 uF; varying vec2 vUv; varying vec3 vDir; void main() {
        vec2 e = min(vUv, 1.0 - vUv);
        float f = smoothstep(0.0, uF.x, e.x) * smoothstep(0.0, uF.y, e.y);
        gl_FragColor = vec4(uK * f * (0.85 + 0.15 * vUv.y), 1.0); }`,
    }));
    m.position.copy(dir).normalize().multiplyScalar(dist);
    m.lookAt(0, 0, 0);
    s.add(m);
  };
  const d = (x, y, z) => new THREE.Vector3(x, y, z);
  box(KEY_W * 9, KEY_H * 9, KEY_DIR, KEY_DIST * 9, 6);                // the key softbox
  box(1.6, 6.5, d(-0.85, 0.2, 0.45), 6, 3, [1, 0.98, 0.96]);          // left strip (grip edges)
  box(1.6, 6.5, d(0.85, 0.15, 0.4), 6, 2.2, [0.96, 0.98, 1]);         // right strip, a little weaker
  box(6, 1.8, d(0, 0.35, -1), 6, 3, [0.95, 0.96, 1]);                 // back rim over the top edge
  box(9, 2.5, d(0, -0.8, 0.6), 6, 0.5);                               // floor bounce
  box(8, 4.5, d(0, -0.05, 1), 6, 1.1, [1, 1, 1], 0.35);               // big white card behind the camera (front fill)
  return s;
}


const parts = new Map(); // name -> { mesh, ids, pivot? }
const sticks = [];       // the two stick pivots' userData (input + stick-feel motion), for the frame loop
const pickMeshes = [];   // every part mesh and the shell, for the raycasts
let bodyMesh = null;
let modelRoot = null;    // the glTF scene; turned to follow the real controller
let motion = null;       // motion.js instance
let designs = null;      // designs.js instance (paints every look)
let decalEngine = null;  // decals.js instance (projected pictures and text)
let placingDecal = null; // decal id waiting for a click on the model
let selDecal = null;     // decal selected in the skin sheet
let states = {};
let lastAxes = null;
let hovered = null;      // button id under the cursor
let dirty = true;

const tip = document.createElement("div");
tip.className = "view3d-tip";
tip.hidden = true;
host.append(tip);

const isSkirt = (o) => o.userData?.skirt === true || /skirt$/i.test(o.name || "");

modelLoader().load(MODEL, onModel, undefined, (err) => {
  host.classList.add("failed");
  host.querySelector(".view3d-loading").textContent = `Couldn't load the 3D model: ${err?.message ?? err}`;
});

async function onModel(gltf) {
  const root = gltf.scene;
  // Collect first: re-parenting during traverse() would skip siblings.
  const meshes = [];
  root.traverse((o) => o.isMesh && meshes.push(o));
  const skirts = meshes.filter(isSkirt);
  for (const o of skirts) {
    // Socket walls stay in the shell and read as shadow (the inside of the socket).
    o.material = new THREE.MeshStandardMaterial({ color: SOCKET, roughness: 0.95, metalness: 0, envMapIntensity: 0.15, side: THREE.DoubleSide });
  }
  for (const o of meshes) {
    if (isSkirt(o)) continue;
    o.material = new THREE.MeshPhysicalMaterial();
    installDesignShader(THREE, o.material, o.geometry); // first, so every later patch draws over it
    installDecalShader(THREE, o.material);              // draws at the design's //@@DECALS marker
    pickMeshes.push(o);
    if (o.name === "Body") { bodyMesh = o; continue; }
    if (o.geometry.attributes._arm) o.userData.arms = armMaterial(o.material); // one-piece D-pad
    if (o.name === "LeftPad" || o.name === "RightPad") {
      const w = createWisp(THREE, o, { renderer });
      w.setColor(mistColor());
      wisps.set(o.name, w);
    }
    const pivot = o.name === "L3" || o.name === "R3" ? stickPivot(o) : null;
    if (pivot) sticks.push(pivot.userData);
    parts.set(o.name, { mesh: o, ids: partIds(o.name), pivot });
  }
  try { motion = createMotion(THREE, root); } catch (e) { console.error("motion.js failed", e); }
  // Dark inside for the shell, so a pressed part never shows a see-through hole (back-face twin).
  let inside = null;
  if (bodyMesh) {
    inside = new THREE.Mesh(bodyMesh.geometry, new THREE.MeshBasicMaterial({ color: SOCKET, side: THREE.BackSide }));
    inside.raycast = () => {};
    bodyMesh.add(inside);
  }
  scene.add(root);
  measureModel(root);
  modelRoot = root;
  const designMeshes = meshes.filter((o) => !isSkirt(o) && o.material?.userData?.design && (o.name === "Body" || parts.has(o.name))).map((o) => ({ mesh: o, part: o.name }));
  designs = createDesigns(THREE, { root, renderer, scene, meshes: designMeshes, sockets: skirts, inside, lights: { key, rim, fill, kick, hemi } });
  designs.setGlow(post.on ? BLOOM.glow : 1);
  decalEngine = createDecals(THREE, { root, meshes: designMeshes, onChange: onDecalsChange });
  addStatusLed(root);
  setupShadow(root);
  host.classList.add("loaded");
  await loadSkin();
  loadStickFeel(stickFeel);
  window.dispatchEvent(new Event("controller3d-ready"));
}

// Thumbsticks swing around their gimbal point inside the shell (extras.motion of type gimbal).
// The stick-feel plugins drive this pivot; motion.js leaves gimbal parts alone.
function stickPivot(o) {
  const g = o.userData?.motion;
  if (g?.type !== "gimbal" || !Array.isArray(g.pivot)) return null;
  // The socket wall stays in the shell, not on the stick.
  for (const s of o.children.filter(isSkirt)) o.parent.attach(s);
  const c = new THREE.Vector3().fromArray(g.pivot);
  const pivot = new THREE.Group();
  pivot.position.copy(c);
  o.parent.add(pivot);
  o.position.sub(c);
  pivot.add(o);
  pivot.userData = {
    tilt: THREE.MathUtils.degToRad(g.tiltDeg ?? 20),
    press: (g.pressMm ?? 1) / 1000,
    depthMm: g.pivotDepthMm ?? 9,
    input: { x: 0, y: 0, pressed: false, touched: false, at: performance.now() },
    motion: null,
  };
  return pivot;
}

// One-piece D-pad: highlight only the arm(s) in play. Per-arm colour, mix amount and glow, picked
// by the vertex's `_ARM` id (flat, so no blending across arms).
function armMaterial(mat) {
  const u = {
    uArmCol: { value: Array.from({ length: 5 }, () => new THREE.Color()) },
    uArmAmt: { value: new Float32Array(5) },
    uArmGlow: { value: new Float32Array(5) },
  };
  const prev = mat.onBeforeCompile, prevKey = mat.customProgramCacheKey;
  mat.onBeforeCompile = function (shader, r) {
    prev?.call(this, shader, r);
    Object.assign(shader.uniforms, u);
    shader.vertexShader = shader.vertexShader
      .replace("#include <common>", "#include <common>\nattribute float _arm;\nflat varying float vArm;")
      .replace("#include <begin_vertex>", "#include <begin_vertex>\nvArm = _arm;");
    shader.fragmentShader = shader.fragmentShader
      .replace("#include <common>", "#include <common>\nflat varying float vArm;\nuniform vec3 uArmCol[5];\nuniform float uArmAmt[5];\nuniform float uArmGlow[5];")
      .replace("#include <color_fragment>", `#include <color_fragment>
        int armI = int(clamp(floor(vArm + 0.5), 0.0, 4.0));
        vec3 armC = uArmCol[0]; float armA = uArmAmt[0]; float armG = uArmGlow[0];
        if (armI == 1) { armC = uArmCol[1]; armA = uArmAmt[1]; armG = uArmGlow[1]; }
        else if (armI == 2) { armC = uArmCol[2]; armA = uArmAmt[2]; armG = uArmGlow[2]; }
        else if (armI == 3) { armC = uArmCol[3]; armA = uArmAmt[3]; armG = uArmGlow[3]; }
        else if (armI == 4) { armC = uArmCol[4]; armA = uArmAmt[4]; armG = uArmGlow[4]; }
        diffuseColor.rgb = mix(diffuseColor.rgb, armC, armA);`)
      .replace("#include <emissivemap_fragment>", "#include <emissivemap_fragment>\ntotalEmissiveRadiance += armC * armG;");
  };
  mat.customProgramCacheKey = function () {
    const mine = this.onBeforeCompile; this.onBeforeCompile = prev;
    let key = ""; try { key = String(prevKey?.call(this) ?? ""); } finally { this.onBeforeCompile = mine; }
    return key + "|dpad-arms";
  };
  return u;
}


// ---------- trackpad finger wisp ----------
// Fine white dust on the pad top moved by a small air simulation the thumb drives (wisp.js): finger position and pressure (lpz / rpz) push the air; touch-down,
// firm press and click add impact bursts; a faint shadow patch sits on the pad material.
const wisps = new Map(); // pad part name -> wisp.js instance
// Per pad: part, its touch and click ids, and its finger position / pressure keys in axes().
const PADS = [
  ["LeftPad", "LeftPadTouch", "LeftPadClick", "lpx", "lpy", "lpz"],
  ["RightPad", "RightPadTouch", "RightPadClick", "rpx", "rpy", "rpz"],
];
// Trackpad mist colour (Settings > General > Trackpad mist), saved in localStorage.
const mistColor = () => store.get("studio.mistColor") || "#f3f6ff";
window.addEventListener("studio:mist", () => { for (const w of wisps.values()) w.setColor(mistColor()); dirty = true; });

// ---------- highlights ----------
const tmpBase = new THREE.Color(), tmpHover = new THREE.Color(), tmpHsl = {};
function baseColor(name, out) {
  const d = designs?.colorOf(name);
  return d ? out.copy(d) : out.set(PRESETS[0].buttons);
}
function hoverOf(base, out) {
  // nudge the part colour toward the opposite lightness so it shows on any skin
  const { h, s, l } = base.getHSL(tmpHsl);
  return out.setHSL(h, s, l > 0.5 ? l - 0.12 : l + 0.12);
}
/** Highlight for a group of button states: { c, amt, glow } or null (plain). Used at once: `c` may be a scratch colour. */
function look(st, hover, base) {
  const any = (k) => st.some((s) => s[k]);
  if (st[0].pressed || (st.length === 1 && any("pressed"))) return { c: COLOR.pressed, amt: 0.38, glow: 0.1 };
  if (any("selected")) return { c: COLOR.selected, amt: 0.38, glow: 0.1 };
  if (any("actsAs")) return { c: COLOR.actsAs, amt: 0.38, glow: 0.1 };
  if (any("touched") || st.slice(1).some((s) => s.pressed)) return { c: COLOR.touched, amt: 0.3, glow: 0.05 };
  if (hover) return { c: hoverOf(base, tmpHover), amt: 1, glow: 0 };
  if (any("game")) return { c: COLOR.game, amt: 0.55, glow: 0.2 };
  return null;
}

function paint() {
  if (!designs) return;
  for (const [name, p] of parts) {
    const m = p.mesh.material;
    baseColor(name, tmpBase);
    const arms = p.mesh.userData.arms;
    if (arms) {
      for (let i = 1; i <= 4; i++) {
        const id = ARM_IDS[i];
        const h = look([states[id] ?? {}], hovered === id, tmpBase);
        arms.uArmCol.value[i].copy(h?.c ?? tmpBase);
        arms.uArmAmt.value[i] = h?.amt ?? 0;
        arms.uArmGlow.value[i] = h?.glow ?? 0;
      }
      m.emissive.setRGB(0, 0, 0);
      continue;
    }
    const st = p.ids.map((id) => states[id] ?? {});
    if (p.pivot) {
      p.pivot.userData.input.pressed = !!st[0].pressed;
      p.pivot.userData.input.touched = !!st[1]?.touched;
    }
    let h = look(st, p.ids.includes(hovered), tmpBase);
    // Trackpads: a resting thumb is shown by the wisp (wisp.js), not by tinting the whole pad,
    // which would wash the glow out. A click still highlights.
    if (wisps.has(name) && !st[0].pressed && h?.c === COLOR.touched) h = null;
    // Triggers are analog: light up as soon as they're pulled (not only at the end-of-travel
    // click), growing to the full press highlight by ~40% pull.
    if ((name === "Lt" || name === "Rt") && !h) {
      const pull = name === "Lt" ? lastAxes?.lt ?? 0 : lastAxes?.rt ?? 0;
      if (pull > 0.04) {
        const k = Math.min(1, (pull - 0.04) / 0.36);
        h = { c: COLOR.pressed, amt: 0.38 * k, glow: 0.1 * k };
      }
    }
    // A share of the highlight is mixed in the shader, over the look and the decals (designs.js
    // skHi), plus a faint glow; finish and shading stay readable.
    designs.highlight(p.mesh, h?.c ?? tmpBase, h?.amt ?? 0);
    m.emissive.copy(h?.c ?? tmpBase).multiplyScalar(h?.glow ?? 0);
  }
  dirty = true;
}

// ---------- press physics (motion.js) ----------
const pressed = (id) => !!states[id]?.pressed;
const BUTTON_PARTS = ["A", "B", "X", "Y", "Steam", "View", "Menu", "Qam", "L4", "L5", "R4", "R5", "Lb", "Rb"];
function drive() {
  if (!motion?.parts?.length) return;
  const set = (n, v) => { try { motion.set(n, v); } catch (e) { console.warn("motion.set", n, e); } };
  for (const n of BUTTON_PARTS) set(n, pressed(n) ? 1 : 0);
  set("LeftPad", pressed("LeftPadClick") ? 1 : 0);
  set("RightPad", pressed("RightPadClick") ? 1 : 0);
  // Triggers follow the analog pull; the click bit (end of travel) is the fallback.
  set("Lt", Math.max(lastAxes?.lt ?? 0, pressed("LeftTriggerClick") ? 1 : 0));
  set("Rt", Math.max(lastAxes?.rt ?? 0, pressed("RightTriggerClick") ? 1 : 0));
  const up = pressed("DpadUp"), down = pressed("DpadDown"), left = pressed("DpadLeft"), right = pressed("DpadRight");
  set("Dpad", { x: (right ? 1 : 0) - (left ? 1 : 0), y: (up ? 1 : 0) - (down ? 1 : 0), up, down, left, right });
  dirty = true;
}

// ---------- picking ----------
const ray = new THREE.Raycaster();
const ndc = new THREE.Vector2();
const tmpV = new THREE.Vector3(), tmpV2 = new THREE.Vector3();
/** The nearest hit on the controller (a part or the shell) under a screen point, or undefined. */
function castAt(clientX, clientY) {
  const r = renderer.domElement.getBoundingClientRect();
  ndc.set(((clientX - r.left) / r.width) * 2 - 1, -((clientY - r.top) / r.height) * 2 + 1);
  ray.setFromCamera(ndc, camera);
  return ray.intersectObjects(pickMeshes, false)[0];
}
/** Button id under the pointer (D-pad: the arm), or null. */
function pick(ev) {
  const hit = castAt(ev.clientX, ev.clientY);
  if (!hit || hit.object === bodyMesh) return null;
  const arm = hit.object.geometry.attributes._arm;
  if (arm && hit.face) {
    let i = Math.round(arm.getX(hit.face.a));
    if (!(i >= 1 && i <= 4)) {
      // hub: the arm the cursor leans toward
      const g = hit.object.geometry;
      if (!g.boundingBox) g.computeBoundingBox();
      const local = hit.object.worldToLocal(tmpV.copy(hit.point)).sub(g.boundingBox.getCenter(tmpV2));
      i = Math.abs(local.x) > Math.abs(local.y) ? (local.x > 0 ? 2 : 4) : (local.y > 0 ? 1 : 3);
    }
    return ARM_IDS[i];
  }
  return partIds(hit.object.name)[0];
}

let downAt = null;
renderer.domElement.addEventListener("pointerdown", (e) => (downAt = { x: e.clientX, y: e.clientY }));
renderer.domElement.addEventListener("pointerup", (e) => {
  if (!downAt) return;
  const moved = Math.hypot(e.clientX - downAt.x, e.clientY - downAt.y);
  downAt = null;
  if (moved > 4) return; // that was a drag to rotate
  if (placingDecal != null) { placeDecalAt(e); return; }
  const id = pick(e);
  if (id) api.onPick?.(id);
});
renderer.domElement.addEventListener("pointermove", (e) => {
  if (e.buttons) return;
  if (placingDecal != null) { renderer.domElement.style.cursor = "crosshair"; tip.hidden = true; return; }
  const id = pick(e);
  if (id !== hovered) {
    hovered = id;
    renderer.domElement.style.cursor = id ? "pointer" : "grab";
    paint();
  }
  if (id) {
    const name = [...parts].find(([, p]) => p.ids.includes(id))?.[0];
    const ids = name && name !== "Dpad" ? partIds(name) : [id];
    tip.textContent = ids.map((x) => states[x]?.label).filter(Boolean)[0] ?? id;
    const r = host.getBoundingClientRect();
    tip.style.left = `${e.clientX - r.left + 14}px`;
    tip.style.top = `${e.clientY - r.top + 10}px`;
    tip.hidden = false;
  } else tip.hidden = true;
});
renderer.domElement.addEventListener("pointerleave", () => {
  tip.hidden = true;
  if (hovered) { hovered = null; paint(); }
});

// ---------- render pipeline ----------
// High / Balanced draw the scene into a linear HDR target (half float, 4x MSAA), then:
//   AO        (High) scalable ambient obscurance at half resolution from the depth buffer, with a
//             depth-aware blur; darkens seams, sockets and the gaps round buttons a little.
//   bloom     mip-chain bloom as in Jimenez, "Next Generation Post Processing in Call of Duty:
//             Advanced Warfare" (SIGGRAPH 2014): 13-tap downsamples (Karis average on the first,
//             against fireflies), 3x3 tent upsamples added back up the chain. A soft-knee
//             threshold well above paper white, so only emissive things bloom (the LED lens, neon,
//             glowing decals); lit plastic and most highlights stay crisp.
//   output    tone mapping (renderer.toneMapping, which designs set) and sRGB, premultiplied for
//             the transparent canvas: the page behind still shows, bloom spills over it additively.
//             Plus a little dither against banding in dark gradients.
// Low has no post (the LED's flat glow instead of bloom): it draws tone-mapped sRGB into a 4x MSAA
// RGBA8 target, exactly what an antialiased canvas held, and copies that to the canvas.
// Settings > General > 3D quality; localStorage "studio.quality3d" (high | balanced | low). Without an
// explicit choice it starts at High and steps down when frames stay under ~40 fps (remembered in
// "studio.quality3d.auto").
const QUALITY = { // best first: the automatic step-down walks this order
  high: { name: "High", post: true, ao: true, mips: 6, maxDpr: 2 },
  balanced: { name: "Balanced", post: true, ao: false, mips: 5, maxDpr: 1.5 },
  low: { name: "Low", post: false, ao: false, mips: 0, maxDpr: 1.25 },
};
const QUALITY_ORDER = Object.keys(QUALITY);
const MSAA = 4; // samples of the scene target at every level
// threshold/knee: scene-referred radiance (before exposure); paper white is ~1. glow: gain on the
// designs' emissive (neon, glowing patterns and decals) so it reaches the bloom.
const BLOOM = { threshold: 2.6, knee: 1.2, strength: 1.0, radius: 1.25, glow: 2.2 };
const AO = { radius: 0.0045, intensity: 1.1, bias: 0.04, samples: 12 };
const post = { on: false, level: "high", targets: null, w: 0, h: 0, mats: null };
const canPost = (() => {
  const gl = renderer.getContext();
  return renderer.capabilities.isWebGL2 && !!(gl.getExtension("EXT_color_buffer_float") || gl.getExtension("EXT_color_buffer_half_float"));
})();
/** The saved level: your choice, or (auto = true) what the automatic step-down settled on; null if none. */
const savedQuality = (auto) => { const v = store.get(auto ? "studio.quality3d.auto" : "studio.quality3d"); return QUALITY[v] ? v : null; };

// One big triangle covering the screen, for the full-screen passes.
const fsCam = new THREE.OrthographicCamera(-1, 1, 1, -1, 0, 1);
const fsGeo = new THREE.BufferGeometry();
fsGeo.setAttribute("position", new THREE.Float32BufferAttribute([-1, 3, 0, -1, -1, 0, 3, -1, 0], 3));
fsGeo.setAttribute("uv", new THREE.Float32BufferAttribute([0, 2, 0, 0, 2, 0], 2));
const fsQuad = new THREE.Mesh(fsGeo);
fsQuad.frustumCulled = false;
function fsPass(material, target) {
  fsQuad.material = material;
  renderer.setRenderTarget(target);
  renderer.render(fsQuad, fsCam);
}
const FS_VERT = "varying vec2 vUv; void main() { vUv = uv; gl_Position = vec4(position.xy, 0.0, 1.0); }";
const fsMat = (frag, uniforms, extra) => new THREE.ShaderMaterial({
  vertexShader: FS_VERT, fragmentShader: frag, uniforms, depthTest: false, depthWrite: false, blending: THREE.NoBlending, toneMapped: false, ...extra,
});

function postMaterials() {
  const down = (first) => fsMat(/* glsl */`
    uniform sampler2D tSrc; uniform vec2 uTexel; uniform float uThreshold, uKnee;
    varying vec2 vUv;
    vec3 S(vec2 o) { return min(texture2D(tSrc, vUv + o * uTexel).rgb, vec3(1e4)); }
    float L(vec3 c) { return dot(c, vec3(0.2126, 0.7152, 0.0722)); }
    void main() {
      vec3 a = S(vec2(-2, 2)), b = S(vec2(0, 2)), c = S(vec2(2, 2));
      vec3 d = S(vec2(-2, 0)), e = S(vec2(0, 0)), f = S(vec2(2, 0));
      vec3 g = S(vec2(-2, -2)), h = S(vec2(0, -2)), i = S(vec2(2, -2));
      vec3 j = S(vec2(-1, 1)), k = S(vec2(1, 1)), l = S(vec2(-1, -1)), m = S(vec2(1, -1));
      ${first ? `
      // Firefly clamp: a sample may be at most 4x the neighbourhood mean, so a thin specular glint
      // sweeping over the curved shell can't flash into the bloom; broad emitters (LED lens, neon)
      // raise their own mean and keep their glow.
      float mu = (L(a) + L(b) + L(c) + L(d) + L(e) + L(f) + L(g) + L(h) + L(i) + L(j) + L(k) + L(l) + L(m)) / 13.0;
      float cap = 4.0 * mu + 1e-4;
      a *= min(1.0, cap / max(L(a), 1e-4)); b *= min(1.0, cap / max(L(b), 1e-4)); c *= min(1.0, cap / max(L(c), 1e-4));
      d *= min(1.0, cap / max(L(d), 1e-4)); e *= min(1.0, cap / max(L(e), 1e-4)); f *= min(1.0, cap / max(L(f), 1e-4));
      g *= min(1.0, cap / max(L(g), 1e-4)); h *= min(1.0, cap / max(L(h), 1e-4)); i *= min(1.0, cap / max(L(i), 1e-4));
      j *= min(1.0, cap / max(L(j), 1e-4)); k *= min(1.0, cap / max(L(k), 1e-4)); l *= min(1.0, cap / max(L(l), 1e-4)); m *= min(1.0, cap / max(L(m), 1e-4));
      // Karis average of the five 2x2 groups, then the soft-knee threshold.
      vec3 g0 = (a + b + d + e) * 0.25, g1 = (b + c + e + f) * 0.25, g2 = (d + e + g + h) * 0.25, g3 = (e + f + h + i) * 0.25, g4 = (j + k + l + m) * 0.25;
      float w0 = 0.125 / (1.0 + L(g0)), w1 = 0.125 / (1.0 + L(g1)), w2 = 0.125 / (1.0 + L(g2)), w3 = 0.125 / (1.0 + L(g3)), w4 = 0.5 / (1.0 + L(g4));
      vec3 col = (g0 * w0 + g1 * w1 + g2 * w2 + g3 * w3 + g4 * w4) / (w0 + w1 + w2 + w3 + w4);
      float br = max(col.r, max(col.g, col.b));
      float rq = clamp(br - uThreshold + uKnee, 0.0, 2.0 * uKnee);
      rq = rq * rq / (4.0 * uKnee + 1e-5);
      col *= max(rq, br - uThreshold) / max(br, 1e-5);` : `
      vec3 col = e * 0.125 + (a + c + g + i) * 0.03125 + (b + d + f + h) * 0.0625 + (j + k + l + m) * 0.125;`}
      gl_FragColor = vec4(col, 1.0);
    }`, { tSrc: { value: null }, uTexel: { value: new THREE.Vector2() }, uThreshold: { value: 1 }, uKnee: { value: 0.5 } });
  const up = fsMat(/* glsl */`
    uniform sampler2D tSrc; uniform vec2 uTexel; uniform float uRadius;
    varying vec2 vUv;
    vec3 S(vec2 o) { return texture2D(tSrc, vUv + o * uTexel * uRadius).rgb; }
    void main() {
      vec3 col = S(vec2(0)) * 4.0
        + (S(vec2(0, 1)) + S(vec2(-1, 0)) + S(vec2(1, 0)) + S(vec2(0, -1))) * 2.0
        + S(vec2(-1, 1)) + S(vec2(1, 1)) + S(vec2(-1, -1)) + S(vec2(1, -1));
      gl_FragColor = vec4(col / 16.0, 1.0);
    }`, { tSrc: { value: null }, uTexel: { value: new THREE.Vector2() }, uRadius: { value: 1 } }, {
    blending: THREE.CustomBlending, blendEquation: THREE.AddEquation, blendSrc: THREE.OneFactor, blendDst: THREE.OneFactor,
  });
  // Scalable ambient obscurance (McGuire et al. 2012), cosine-weighted, falloff to `radius`.
  const ao = fsMat(/* glsl */`
    uniform sampler2D tDepth; uniform mat4 uProjInv; uniform vec2 uRes, uFull;
    uniform float uRadius, uProjScale, uIntensity, uBias;
    varying vec2 vUv;
    vec3 P(vec2 uv) { float d = textureLod(tDepth, uv, 0.0).r; vec4 p = uProjInv * vec4(vec3(uv, d) * 2.0 - 1.0, 1.0); return p.xyz / p.w; }
    void main() {
      float d0 = texture2D(tDepth, vUv).r;
      if (d0 >= 1.0) { gl_FragColor = vec4(1.0, 0.0, 0.0, 1.0); return; }
      vec3 p = P(vUv);
      vec3 pr = P(vUv + vec2(uFull.x, 0.0)), pl = P(vUv - vec2(uFull.x, 0.0));
      vec3 pu = P(vUv + vec2(0.0, uFull.y)), pd = P(vUv - vec2(0.0, uFull.y));
      vec3 dx = abs(pr.z - p.z) < abs(p.z - pl.z) ? pr - p : p - pl;
      vec3 dy = abs(pu.z - p.z) < abs(p.z - pd.z) ? pu - p : p - pd;
      vec3 n = normalize(cross(dx, dy));
      float rPx = uRadius * uProjScale / -p.z;
      float spin = 6.2831853 * fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))));
      float occ = 0.0, r2 = uRadius * uRadius;
      for (int i = 0; i < ${AO.samples}; i++) {
        float t = (float(i) + 0.5) / ${AO.samples}.0;
        float th = spin + float(i) * 2.3999632;
        vec3 q = P(vUv + vec2(cos(th), sin(th)) * (t * rPx) / uRes);
        vec3 v = q - p;
        float vv = dot(v, v);
        float fall = max(0.0, 1.0 - vv / r2);
        occ += fall * max(0.0, dot(v, n) * inversesqrt(vv + 1e-9) - uBias);
      }
      float a = clamp(1.0 - uIntensity * occ / ${AO.samples}.0 * 2.0, 0.0, 1.0);
      gl_FragColor = vec4(a, -p.z, 0.0, 1.0);
    }`, {
    tDepth: { value: null }, uProjInv: { value: new THREE.Matrix4() }, uRes: { value: new THREE.Vector2() }, uFull: { value: new THREE.Vector2() },
    uRadius: { value: AO.radius }, uProjScale: { value: 1 }, uIntensity: { value: AO.intensity }, uBias: { value: AO.bias },
  });
  // Depth-aware blur of the AO (9 taps, run across then down).
  const aoBlur = fsMat(/* glsl */`
    uniform sampler2D tSrc; uniform vec2 uStep;
    varying vec2 vUv;
    void main() {
      vec4 c = texture2D(tSrc, vUv);
      if (c.g <= 0.0) { gl_FragColor = c; return; }
      float sum = c.r, wsum = 1.0;
      for (int i = -4; i <= 4; i++) {
        if (i == 0) continue;
        vec4 s = texture2D(tSrc, vUv + uStep * float(i));
        float w = exp(-float(i * i) / 8.0) * max(0.0, 1.0 - abs(s.g - c.g) / c.g * 60.0) * step(0.0001, s.g);
        sum += s.r * w; wsum += w;
      }
      gl_FragColor = vec4(sum / wsum, c.g, 0.0, 1.0);
    }`, { tSrc: { value: null }, uStep: { value: new THREE.Vector2() } });
  // Tone map + sRGB (three adds toneMapping() and linearToOutputTexel() for the renderer's settings).
  const out = fsMat(/* glsl */`
      uniform sampler2D tHdr, tBloom, tAo; uniform float uBloom, uAo;
      varying vec2 vUv;
      vec3 tm(vec3 c) {
        #ifdef TONE_MAPPING
        c = toneMapping(c);
        #endif
        return linearToOutputTexel(vec4(c, 1.0)).rgb;
      }
      void main() {
        vec4 s = texture2D(tHdr, vUv);
        float a = clamp(s.a, 0.0, 1.0);
        vec3 c = s.rgb;
        if (uAo > 0.0) c *= mix(1.0, texture2D(tAo, vUv).r, uAo);
        vec3 b = uBloom > 0.0 ? texture2D(tBloom, vUv).rgb * uBloom : vec3(0.0);
        // premultiplied: the model tone mapped with its own bloom, the bloom alone over the page
        vec3 fg = a > 0.0 ? tm(c / a + b) : vec3(0.0);
        vec3 bg = uBloom > 0.0 ? tm(b) : vec3(0.0);
        vec3 col = fg * a + bg * (1.0 - a);
        float n = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))));
        col += (n - 0.5) / 255.0 * step(0.002, a + bg.r + bg.g + bg.b);
        gl_FragColor = vec4(max(col, 0.0), a);
      }`, { tHdr: { value: null }, tBloom: { value: null }, tAo: { value: null }, uBloom: { value: 0 }, uAo: { value: 0 } }, { toneMapped: true });
  // Low: the resolved target is already tone mapped and encoded; copy it as it is.
  const copy = fsMat("uniform sampler2D tSrc; varying vec2 vUv; void main() { gl_FragColor = texture2D(tSrc, vUv); }", { tSrc: { value: null } });
  return { down0: down(true), down: down(false), up, ao, aoBlur, out, copy };
}

function disposeTargets() {
  const t = post.targets;
  if (!t) return;
  t.hdr?.depthTexture?.dispose();
  for (const r of [t.hdr, t.low, t.ao, t.ao2, ...(t.mips ?? [])]) r?.dispose();
  post.targets = null;
}
/** (Re)build the HDR target, AO and bloom chain (Low: its MSAA target) for this drawing-buffer size and quality. */
const bufSize = new THREE.Vector2();
function buildTargets() {
  const q = QUALITY[post.level];
  const size = renderer.getDrawingBufferSize(bufSize);
  const w = Math.max(1, size.x), h = Math.max(1, size.y);
  if (post.targets && post.w === w && post.h === h && post.targets.level === post.level) return;
  disposeTargets();
  post.w = w; post.h = h;
  if (!q.post) {
    // Drawn as if it were the canvas: three tone-maps and sRGB-encodes in the shaders for an XR-flagged
    // target (that is the only thing the flag changes outside WebXR) and stores plain RGBA8, so the
    // resolve averages the same encoded samples an antialiased canvas did.
    const low = new THREE.WebGLRenderTarget(w, h, { samples: MSAA, colorSpace: renderer.outputColorSpace, minFilter: THREE.NearestFilter, magFilter: THREE.NearestFilter, generateMipmaps: false });
    low.texture.internalFormat = "RGBA8";
    low.isXRRenderTarget = true;
    post.targets = { level: post.level, low };
    return;
  }
  const half = { type: THREE.HalfFloatType, depthBuffer: false };
  const hdr = new THREE.WebGLRenderTarget(w, h, { type: THREE.HalfFloatType, samples: MSAA });
  if (q.ao) hdr.depthTexture = new THREE.DepthTexture(w, h, THREE.UnsignedIntType);
  const hw = Math.max(1, w >> 1), hh = Math.max(1, h >> 1);
  const mips = [];
  for (let i = 0, mw = hw, mh = hh; i < q.mips && mw >= 2 && mh >= 2; i++, mw >>= 1, mh >>= 1) mips.push(new THREE.WebGLRenderTarget(mw, mh, half));
  post.targets = {
    level: post.level, hdr, mips,
    ao: q.ao ? new THREE.WebGLRenderTarget(hw, hh, half) : null,
    ao2: q.ao ? new THREE.WebGLRenderTarget(hw, hh, half) : null,
  };
}

// ---------- soft shadow behind the model (High and Balanced) ----------
// The controller floats over the app's page, so a ground plane makes no sense; instead a soft
// shadow falls on an invisible wall just behind it, cast along SHADOW_DIR (a big soft light from
// the front, a little above), as drei's ContactShadows does on a floor: render how close each part
// is to the wall, seen from the wall, blur it, and lay it on the wall. Parts near the wall give a
// darker shadow. Redrawn with each frame (only when something moved).
const SHADOW_DIR = new THREE.Vector3(0.03, -0.3, -1).normalize(); // the direction the light travels
const SHADOW = { size: 256, opacity: 0.55, reach: 0.11, blur: 2.2 };
const shadow = { rt: null, rt2: null, cam: new THREE.OrthographicCamera(-1, 1, 1, -1, 0, 1), mesh: null, depthMat: null, blurMat: null, z: 0, hide: [], was: [] };
function setupShadow(root) {
  const radius = Math.max(...cam.corners.map((c) => c.length()), 0.05);
  shadow.z = -(radius + 0.012);
  shadow.rt = new THREE.WebGLRenderTarget(SHADOW.size, SHADOW.size, { depthBuffer: true });
  shadow.rt2 = new THREE.WebGLRenderTarget(SHADOW.size, SHADOW.size, { depthBuffer: false });
  // Shadow camera on the wall, looking back up the light toward the model.
  const t = shadow.z / SHADOW_DIR.z;
  const c = shadow.cam, half = radius * 1.35;
  c.left = -half; c.right = half; c.top = half; c.bottom = -half;
  c.near = 0; c.far = t + radius * 2;
  c.position.copy(SHADOW_DIR).multiplyScalar(t);
  c.lookAt(c.position.clone().sub(SHADOW_DIR));
  c.updateProjectionMatrix(); c.updateMatrixWorld(true);
  shadow.depthMat = new THREE.ShaderMaterial({
    side: THREE.DoubleSide,
    uniforms: { uZ: { value: shadow.z }, uDirZ: { value: -SHADOW_DIR.z }, uReach: { value: SHADOW.reach } },
    vertexShader: "varying float vZ; void main() { vec4 w = modelMatrix * vec4(position, 1.0); vZ = w.z; gl_Position = projectionMatrix * viewMatrix * w; }",
    fragmentShader: `uniform float uZ, uDirZ, uReach; varying float vZ;
      void main() { float s = clamp((vZ - uZ) / uDirZ / uReach, 0.0, 1.0); float d = 1.0 - s; gl_FragColor = vec4(d * d, 0.0, 0.0, 1.0); }`,
  });
  shadow.blurMat = fsMat(/* glsl */`
    uniform sampler2D tSrc; uniform vec2 uStep; varying vec2 vUv;
    void main() {
      float s = 0.0;
      for (int i = -4; i <= 4; i++) s += texture2D(tSrc, vUv + uStep * float(i)).r * exp(-float(i * i) / 8.0);
      gl_FragColor = vec4(s / 4.9867, 0.0, 0.0, 1.0);
    }`, { tSrc: { value: null }, uStep: { value: new THREE.Vector2() } });
  const vp = new THREE.Matrix4().multiplyMatrices(c.projectionMatrix, c.matrixWorldInverse);
  shadow.mesh = new THREE.Mesh(new THREE.PlaneGeometry(radius * 6, radius * 6), new THREE.ShaderMaterial({
    transparent: true, depthWrite: false, toneMapped: false,
    uniforms: { tShadow: { value: shadow.rt.texture }, uVP: { value: vp }, uOpacity: { value: SHADOW.opacity } },
    vertexShader: "varying vec3 vW; void main() { vec4 w = modelMatrix * vec4(position, 1.0); vW = w.xyz; gl_Position = projectionMatrix * viewMatrix * w; }",
    fragmentShader: `uniform sampler2D tShadow; uniform mat4 uVP; uniform float uOpacity; varying vec3 vW;
      void main() {
        vec4 p = uVP * vec4(vW, 1.0); vec2 uv = p.xy / p.w * 0.5 + 0.5;
        vec2 e = min(uv, 1.0 - uv);
        float a = texture2D(tShadow, uv).r * smoothstep(0.0, 0.08, min(e.x, e.y)) * uOpacity;
        gl_FragColor = vec4(0.0, 0.0, 0.0, a);
      }`,
  }));
  shadow.mesh.position.z = shadow.z;
  shadow.mesh.renderOrder = -10;
  shadow.mesh.raycast = () => {};
  shadow.mesh.visible = false;
  scene.add(shadow.mesh);
  // What casts no shadow: the wall itself, the LED's flat glow, points and sprites.
  shadow.hide.push(shadow.mesh);
  if (led.glow) shadow.hide.push(led.glow);
  root.traverse((o) => { if (o.isPoints || o.isSprite) shadow.hide.push(o); });
}
function renderShadow() {
  const { hide, was } = shadow;
  for (let i = 0; i < hide.length; i++) { was[i] = hide[i].visible; hide[i].visible = false; }
  scene.overrideMaterial = shadow.depthMat;
  renderer.setRenderTarget(shadow.rt);
  renderer.clear();
  renderer.render(scene, shadow.cam);
  scene.overrideMaterial = null;
  for (let i = 0; i < hide.length; i++) hide[i].visible = was[i];
  const b = shadow.blurMat.uniforms, px = SHADOW.blur / SHADOW.size;
  b.tSrc.value = shadow.rt.texture; b.uStep.value.set(px, 0); fsPass(shadow.blurMat, shadow.rt2);
  b.tSrc.value = shadow.rt2.texture; b.uStep.value.set(0, px); fsPass(shadow.blurMat, shadow.rt);
}

/** Draw one frame of the view with the current quality. */
function renderView() {
  if (shadow.mesh) shadow.mesh.visible = post.on;
  // The demo reel (and the LED close-up test) place the camera in Scene.onBeforeRender when it's
  // called for the canvas (target null); the scene renders to a target, so call it here.
  scene.onBeforeRender(renderer, scene, camera, null);
  buildTargets();
  post.mats ??= postMaterials();
  const t = post.targets, M = post.mats;
  if (!post.on) {
    renderer.setRenderTarget(t.low);
    renderer.render(scene, camera);
    M.copy.uniforms.tSrc.value = t.low.texture;
    fsPass(M.copy, null);
    return;
  }
  if (shadow.mesh) renderShadow();
  const autoClear = renderer.autoClear;
  renderer.setRenderTarget(t.hdr);
  renderer.clear();
  renderer.autoClear = false;
  renderer.render(scene, camera);

  if (t.ao) {
    const u = M.ao.uniforms;
    u.tDepth.value = t.hdr.depthTexture;
    u.uProjInv.value.copy(camera.projectionMatrixInverse);
    u.uRes.value.set(t.ao.width, t.ao.height);
    u.uFull.value.set(1 / t.hdr.width, 1 / t.hdr.height);
    u.uProjScale.value = camera.projectionMatrix.elements[5] * t.ao.height * 0.5;
    fsPass(M.ao, t.ao);
    M.aoBlur.uniforms.tSrc.value = t.ao.texture; M.aoBlur.uniforms.uStep.value.set(1 / t.ao.width, 0);
    fsPass(M.aoBlur, t.ao2);
    M.aoBlur.uniforms.tSrc.value = t.ao2.texture; M.aoBlur.uniforms.uStep.value.set(0, 1 / t.ao.height);
    fsPass(M.aoBlur, t.ao);
  }

  if (t.mips.length) {
    const exp = Math.max(0.1, renderer.toneMappingExposure);
    let src = t.hdr.texture, sw = t.hdr.width, sh = t.hdr.height;
    for (let i = 0; i < t.mips.length; i++) {
      const m = i === 0 ? M.down0 : M.down;
      m.uniforms.tSrc.value = src; m.uniforms.uTexel.value.set(1 / sw, 1 / sh);
      m.uniforms.uThreshold.value = BLOOM.threshold / exp; m.uniforms.uKnee.value = BLOOM.knee / exp;
      fsPass(m, t.mips[i]);
      src = t.mips[i].texture; sw = t.mips[i].width; sh = t.mips[i].height;
    }
    for (let i = t.mips.length - 2; i >= 0; i--) {
      const s = t.mips[i + 1];
      M.up.uniforms.tSrc.value = s.texture; M.up.uniforms.uTexel.value.set(1 / s.width, 1 / s.height);
      M.up.uniforms.uRadius.value = BLOOM.radius;
      fsPass(M.up, t.mips[i]); // added onto this level (blending one + one)
    }
  }

  const o = M.out.uniforms;
  o.tHdr.value = t.hdr.texture;
  o.tBloom.value = t.mips[0]?.texture ?? null;
  o.uBloom.value = t.mips.length ? BLOOM.strength / t.mips.length : 0;
  o.tAo.value = t.ao?.texture ?? null;
  o.uAo.value = t.ao ? 1 : 0;
  fsPass(M.out, null);
  renderer.autoClear = autoClear;
}

/** Switch the quality level (pixel ratio, targets, LED style). */
function applyQuality(level) {
  post.level = canPost || !QUALITY[level].post ? level : "low";
  const q = QUALITY[post.level];
  post.on = q.post;
  if (!post.on) disposeTargets();
  renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, q.maxDpr));
  fps.reset(performance.now());
  applyLed();
  designs?.setGlow(post.on ? BLOOM.glow : 1);
  resize();
  window.dispatchEvent(new CustomEvent("studio:quality3d", { detail: qualityInfo() }));
}
function qualityInfo() {
  const chosen = savedQuality();
  return { level: post.level, chosen, lowered: !chosen && post.level !== "high", supported: canPost, levels: QUALITY_ORDER.map((id) => ({ id, name: QUALITY[id].name })) };
}
/** Settings: pick a level (saved), or null to go back to automatic (High, lowered if it's slow). */
function setQuality(level) {
  if (!QUALITY[level]) level = null;
  store.set("studio.quality3d", level ?? "");
  store.set("studio.quality3d.auto", "");
  applyQuality(level ?? "high");
}

// Auto fallback: without an explicit choice, measure the frame rate while the view animates
// (it only renders when something changes) and step down a level when it stays under ~40 fps.
// Not under automation or the demo reel's virtual clock (window.__vclock, frame times there say
// nothing about the GPU), nor while the window is hidden.
const fps = {
  frames: 0, time: 0, last: 0, warmUntil: 0,
  reset(now) { this.frames = 0; this.time = 0; this.last = 0; this.warmUntil = now + 4000; },
  sample(now) {
    if (savedQuality() || navigator.webdriver || window.__vclock || document.hidden || now < this.warmUntil) { this.last = now; return; }
    const dt = now - this.last;
    this.last = now;
    if (dt <= 0 || dt > 250) return; // not a continuous run of frames
    this.frames++; this.time += dt;
    if (this.time < 3000) return;
    const rate = (1000 * this.frames) / this.time;
    this.frames = 0; this.time = 0;
    if (rate >= 40) return;
    const next = QUALITY_ORDER[QUALITY_ORDER.indexOf(post.level) + 1];
    if (!next) return;
    console.info(`3D view: ${rate.toFixed(0)} fps, quality ${post.level} -> ${next}`);
    store.set("studio.quality3d.auto", next);
    applyQuality(next);
  },
};

// ---------- loop ----------
function resize() {
  const w = host.clientWidth, h = host.clientHeight;
  if (!w || !h) return;
  renderer.setSize(w, h, false);
  camera.aspect = w / h;
  camera.updateProjectionMatrix();
  dirty = true;
}

// The view is live only while its page is shown and the window is visible. Both loops below (the
// render loop and the decal overlay) and pose tracking stop otherwise, so other pages and the tray
// cost nothing. Visibility is cached from events (the host's ResizeObserver sees it go to and from
// 0x0 when its page is hidden or shown; "visibilitychange" for the window), never read per frame.
let hostShown = host.offsetParent !== null;
let loopOn = false;
const viewLive = () => hostShown && !document.hidden;
function wakeView() {
  if (viewLive()) {
    cancelRelease();
    if (gpu.released) restoreGpu();
    else if (!loopOn && !gpu.restoring) { loopOn = true; requestAnimationFrame(frame); }
  } else scheduleRelease();
  syncTracking();
}
new ResizeObserver(([e]) => {
  resize();
  const shown = e.contentRect.width > 0 && e.contentRect.height > 0;
  if (shown !== hostShown) { hostShown = shown; wakeView(); }
}).observe(host);
// Shown again: ask for tracking even if we think it's on (Studio turns it off when it hides the window).
document.addEventListener("visibilitychange", () => { if (!document.hidden) trackingOn = null; wakeView(); });

// ---------- stick feel (pluggable, see sticks/measured.js for the contract) ----------
// Measured from Valve's mesh (mm): shaft radius, cap radius, cap top above the shell surface,
// radius where the fixed shell ring starts, and the ring lip height.
const STICK_GEOM = { shaftR: 4.75, capR: 8.65, capTop: 8.2, capRimFrom: 5.0, capRimTo: 7.0, ringR: 9.51, ringLipY: -0.5, domeTop: 0.65 };
// "measured" is the native motion (pivot and tilt derived from Valve's CAD); "spring" is the one
// alternative offered in Settings. A saved choice that no longer exists falls back to measured.
const STICK_FEELS = ["measured", "spring"];
const FEEL_KEY = "studio.stickFeel.v2";
let stickFeel = store.get(FEEL_KEY) || "measured";
let lastFrameAt = performance.now();
let lastAnimAt = 0; // last clock step of a moving look

async function loadStickFeel(id) {
  let mod;
  try { mod = await import(`./sticks/${id}.js`); } catch { mod = await import("./sticks/measured.js"); id = "measured"; }
  stickFeel = id;
  store.set(FEEL_KEY, id);
  for (const [name, p] of parts) {
    if (!p.pivot) continue;
    const u = p.pivot.userData;
    // Reset to the model's rest pose before handing the stick to the new module.
    if (!u.base) u.base = { pivot: p.pivot.position.clone(), mesh: p.mesh.position.clone() };
    p.pivot.position.copy(u.base.pivot);
    p.mesh.position.copy(u.base.mesh);
    p.pivot.quaternion.identity();
    const surfaceZ = u.base.pivot.z + u.depthMm / 1000; // shell surface along the stick axis
    const ctx = {
      THREE, pivot: p.pivot, mesh: p.mesh, rest: p.mesh.position.clone(),
      maxTilt: u.tilt, travel: u.press, side: name === "L3" ? "left" : "right", geom: STICK_GEOM,
      setPivotDepth(mm) {
        const world = p.mesh.getWorldPosition(new THREE.Vector3());
        p.pivot.position.z = surfaceZ - mm / 1000;
        p.pivot.updateMatrixWorld(true);
        p.mesh.position.copy(p.pivot.worldToLocal(world));
        ctx.rest.copy(p.mesh.position);
      },
    };
    u.motion = mod.create(ctx);
    if (!u.plug) u.plug = addWellPlug(p, surfaceZ);
  }
  window.dispatchEvent(new CustomEvent("studio:stick-feel", { detail: id }));
  dirty = true;
}

// A dark well under each stick opening: a gap at the base of a tilted stick shows shadow.
function addWellPlug(p, surfaceZ) {
  const mat = new THREE.MeshBasicMaterial({ color: 0x050506, side: THREE.DoubleSide });
  const well = new THREE.Mesh(new THREE.CylinderGeometry(0.0112, 0.0112, 0.006, 48, 1, true), mat);
  well.rotation.x = Math.PI / 2;
  const floor = new THREE.Mesh(new THREE.CircleGeometry(0.0112, 48), mat);
  const g = new THREE.Group();
  g.add(well, floor);
  well.position.z = -0.0035; // walls from 0.5 to 6.5 mm under the surface
  floor.position.z = -0.0065;
  g.position.set(p.pivot.position.x, p.pivot.position.y, surfaceZ);
  p.pivot.parent.add(g);
  return g;
}

// ---------- status LED ----------
// The small light between View and Menu shows the colour and brightness from the Lighting page.
// Valve's CAD places it on the centre line at Valve z ~6.2 mm (12 mm below the top edge); find the
// exact surface point by casting a ray at the shell from the front.
// How it's drawn:
//   lens   a diffuser disc, hotter in the middle, at HDR radiance (many times paper white), so the
//          bloom pass turns it into a glow. Bloom only spreads pixels that are actually on screen,
//          so the glow is occluded with the lens: nothing shows through or past the shell from the
//          back or the top.
//   spill  a small PointLight 1.5 mm off the surface: a soft coloured pool on the plastic right
//          round it and a faint tint on the walls of View and Menu.
//   glow   only without bloom (3D quality Low): a flat additive disc lying on the shell, depth
//          tested, standing in for the bloom.
const LED_NITS = 8;         // lens radiance at full brightness (x the colour, linear, HDR pipeline)
const LED_SPILL = 8e-5;     // PointLight candela at full brightness (scene units are metres)
const LED_DEFAULT = "#f2f0ff";
const led = { group: null, lens: null, glow: null, light: null, color: new THREE.Color(LED_DEFAULT), level: 1 };
function radialTexture(stops) {
  const c = document.createElement("canvas"); c.width = c.height = 128;
  const x = c.getContext("2d"), grd = x.createRadialGradient(64, 64, 0, 64, 64, 64);
  for (const [t, v] of stops) grd.addColorStop(t, `rgba(255,255,255,${v})`);
  x.fillStyle = grd; x.fillRect(0, 0, 128, 128);
  const tex = new THREE.CanvasTexture(c);
  tex.colorSpace = THREE.SRGBColorSpace;
  return tex;
}
function addStatusLed(root) {
  if (!bodyMesh) return;
  root.updateMatrixWorld(true);
  const box = new THREE.Box3().setFromObject(bodyMesh);
  // Valve frame -> scene: y_scene = -(z_valve - centre_z) / 1000; top edge is box.max.y.
  const y = box.max.y - (6.2 - -5.78) / 1000;
  const ray = new THREE.Raycaster(new THREE.Vector3(0, y, box.max.z + 0.05), new THREE.Vector3(0, 0, -1));
  const hit = ray.intersectObject(bodyMesh, false)[0];
  if (!hit) return;
  const n = hit.face ? hit.face.normal.clone().transformDirection(bodyMesh.matrixWorld) : new THREE.Vector3(0, 0, 1);
  const g = new THREE.Group();
  g.name = "StatusLed";
  g.position.copy(hit.point).addScaledVector(n, 0.00012);
  g.lookAt(hit.point.clone().add(n));
  // Diffuser: bright core, softer rim (a light pipe behind frosted plastic).
  led.lens = new THREE.Mesh(new THREE.CircleGeometry(0.0009, 32), new THREE.MeshBasicMaterial({
    map: radialTexture([[0, 1], [0.45, 0.85], [0.85, 0.5], [1, 0.32]]), color: led.color.clone(),
  }));
  led.glow = new THREE.Mesh(new THREE.CircleGeometry(0.0045, 48), new THREE.MeshBasicMaterial({
    map: radialTexture([[0, 0.55], [0.12, 0.3], [0.4, 0.07], [1, 0]]), color: led.color.clone(),
    blending: THREE.AdditiveBlending, transparent: true, depthWrite: false, toneMapped: false,
  }));
  // Just clear of the shell's curve round the LED; fades out toward grazing views, where a flat
  // disc would give itself away.
  led.glow.position.z = 0.0005;
  const nW = new THREE.Vector3(), toCam = new THREE.Vector3(), at = new THREE.Vector3();
  led.glow.onBeforeRender = (r, s, cam) => {
    nW.set(0, 0, 1).transformDirection(led.glow.matrixWorld);
    toCam.setFromMatrixPosition(cam.matrixWorld).sub(led.glow.getWorldPosition(at)).normalize();
    led.glow.material.opacity = THREE.MathUtils.smoothstep(nW.dot(toCam), 0.25, 0.7);
  };
  led.lens.raycast = led.glow.raycast = () => {};
  led.light = new THREE.PointLight(led.color, 0, 0.04, 2);
  led.light.position.set(0, 0, 0.0015);
  g.add(led.lens, led.glow, led.light);
  root.add(g);
  led.group = g;
  applyLed();
}
function applyLed() {
  if (!led.group) return;
  const k = Math.max(0.06, led.level);
  const hdr = post.on;
  // With bloom: HDR radiance (the core clips to a tinted white, the glow carries the colour).
  // Without: plain bright colour, not tone mapped, plus the flat glow disc.
  led.lens.material.toneMapped = hdr;
  led.lens.material.color.copy(led.color).multiplyScalar(hdr ? LED_NITS * k : 0.4 + 0.6 * k);
  led.lens.material.needsUpdate = true;
  led.glow.visible = !hdr;
  led.glow.material.color.copy(led.color).multiplyScalar(0.25 + 0.75 * k);
  led.light.color.copy(led.color);
  led.light.intensity = LED_SPILL * k;
  dirty = true;
}
/** The Lighting page's LED events: { reset, color ("#rrggbb"), level (0..100) }, any of them. */
function setLed({ reset, color, level }) {
  if (reset) { led.color.set(LED_DEFAULT); led.level = 1; }
  if (color) led.color.set(color);
  if (level != null) led.level = Math.max(0, Math.min(1, level / 100));
  applyLed();
}
window.addEventListener("studio:led", (e) => setLed({ color: e.detail }));
window.addEventListener("studio:led-brightness", (e) => setLed({ level: e.detail }));
window.addEventListener("studio:led-reset", () => setLed({ reset: true }));
setLed(earlyLed()); // the same events from before this file was loaded (kept by boot.js)
// Start from what the controller is set to now.
invoke("get_lighting").then((s) => {
  const c = s.saved?.color ?? s.current;
  const max = s.channel_max || 200;
  if (c && (c.r || c.g || c.b)) {
    const up = (v) => Math.min(255, Math.round((v / max) * 255));
    led.color.setRGB(up(c.r) / 255, up(c.g) / 255, up(c.b) / 255, THREE.SRGBColorSpace);
  }
  const b = s.saved?.brightness ?? s.brightness;
  if (b != null) led.level = b / 100;
  applyLed();
}).catch(() => {});

// ---------- smart camera (features/pose.rs) ----------
// The camera sits still in front; the model turns in front of it. `held` is the orientation that
// follow and your spins build up; what's drawn eases toward it (plus the back-button assist).
//   Smart follow   each pose sample turns `held` by the controller's own turn since the last
//                  sample, so spinning or flipping the real one spins the model the same way, all
//                  the way round (flip it over: the back paddles).
//   Put down       pose.rs says `still`: glide to the front view (face up) or the back view (face
//                  down); on an edge, the nearest view. Picking it up carries on from there.
//   Held steady    views are magnetic: under 25°/s and within 55° of front, back or top, it glides
//                  onto that view. Holding it naturally reads as "front", and gyro drift can't build up.
//   Drag           spins the model; flick it and it keeps spinning with friction. A spin that slows
//                  near a view settles onto it. Double-click (or Recentre) goes back to the front.
//   Back buttons   pressing a paddle, bumper or trigger that faces away swings to the back or top
//                  view; 1.2 s after the last such press it swings back. (Setting.)
//   Framing        the camera distance keeps the whole controller in view at any angle; the wheel zooms.
// Settings: localStorage "studio.camera" = { follow, assist }.
const DEG = Math.PI / 180;
const X_AXIS = new THREE.Vector3(1, 0, 0), Y_AXIS = new THREE.Vector3(0, 1, 0);
const rotX = (deg) => new THREE.Quaternion().setFromAxisAngle(X_AXIS, deg * DEG);
const SNAPS = {
  front: rotX(6),
  back: rotX(6).multiply(new THREE.Quaternion().setFromAxisAngle(Y_AXIS, Math.PI)),
  top: rotX(100), // bumpers and triggers toward you, a little of the back above them
};
// Parts that face away from the front, and the view that shows them.
const ASSIST_VIEW = { L4: "back", L5: "back", R4: "back", R5: "back", Lb: "top", Rb: "top", LeftTriggerClick: "top", RightTriggerClick: "top" };
const CAM = {
  magnetDeg: 55, magnetRate: 25, magnetTau: 0.9, // held steady: glide onto a nearby view
  restTau: 0.35,                                 // put down: glide to front / back
  spinPerPx: 0.009, friction: 0.45,              // drag: rad per pixel, inertia time constant (s)
  snapDeg: 35, snapSpeed: 1.6, snapTau: 0.16,    // a slowing spin settles onto a view
  assistHold: 1200, assistTau: 0.22,             // back-button assist
  margin: 1.1,                                   // framing
};
const IDENTITY_Q = new THREE.Quaternion();
const qa = new THREE.Quaternion(), qb = new THREE.Quaternion();
const va = new THREE.Vector3();
const camPrefs = (() => {
  let s = null;
  try { s = JSON.parse(store.get("studio.camera") || "null"); } catch {}
  return { follow: s?.follow ?? store.get("studio.follow") !== "0", assist: s?.assist ?? true };
})();
const cam = {
  held: SNAPS.front.clone(),   // follow + spins
  shown: SNAPS.front.clone(),  // drawn
  prev: new THREE.Quaternion(), havePrev: false, at: -1e9, sampleAt: 0,
  rate: 0, still: false, wasStill: false, flat: 0,
  manual: false,                // spun by hand / view button since the controller last moved
  settle: null, settleTau: 0.2, // a view `held` glides to
  spin: new THREE.Vector3(),    // rad/s, camera frame
  dragging: false, spun: false, last: null,
  assist: null, assistW: 0, assistUntil: 0, assistDown: false,
  center: new THREE.Vector3(), corners: [], dist: 0.3, zoom: 1,
};

function nearestView(q, maxDeg = 180) {
  let best = null, bestA = maxDeg * DEG;
  for (const [name, s] of Object.entries(SNAPS)) {
    const a = q.angleTo(s);
    if (a < bestA) { bestA = a; best = name; }
  }
  return best;
}
function settleOn(name, tau) {
  if (!name) return;
  cam.settle = SNAPS[name];
  cam.settleTau = tau;
  dirty = true;
}

/** One pose sample from pose.rs. */
function stepPose({ q, still, flat }, now) {
  const cur = qa.set(q[1], q[2], q[3], q[0]).normalize();
  cam.still = !!still;
  cam.flat = flat ?? 0;
  const dt = Math.min(0.1, Math.max(1e-3, (now - (cam.sampleAt || now)) / 1000));
  cam.sampleAt = now;
  if (!camPrefs.follow) { cam.havePrev = false; return; }
  if (cam.havePrev && !cam.still) {
    // The controller's own turn since the last sample, applied to the model in its own frame.
    const d = qb.copy(cam.prev).invert().multiply(cur);
    cam.held.multiply(d).normalize();
    cam.rate += (d.angleTo(IDENTITY_Q) / dt / DEG - cam.rate) * (1 - Math.exp(-dt / 0.2));
  }
  cam.prev.copy(cur);
  cam.havePrev = true;
  const putDown = cam.still && !cam.wasStill;
  cam.wasStill = cam.still;
  if (cam.rate > CAM.magnetRate * 1.5) cam.manual = false; // the real controller is moving again
  if (cam.dragging || cam.spun) return;
  // Once, as it's put down (a mouse spin afterwards stays where you leave it).
  if (putDown) settleOn(cam.flat === 1 ? "front" : cam.flat === -1 ? "back" : nearestView(cam.held), CAM.restTau);
  else if (!cam.still && !cam.manual && cam.rate < CAM.magnetRate) settleOn(nearestView(cam.held, CAM.magnetDeg), CAM.magnetTau);
  else if (!cam.still && !cam.manual && cam.settle) cam.settle = null;
}

/** Back-button assist: called whenever buttons or triggers change. */
function checkAssist() {
  if (!camPrefs.assist || !modelRoot) return;
  const a = lastAxes ?? {};
  const down = Object.keys(ASSIST_VIEW).filter((id) => states[id]?.pressed
    || (id === "LeftTriggerClick" && a.lt > 0.15) || (id === "RightTriggerClick" && a.rt > 0.15));
  if (!down.length) {
    // Let go: stay a moment, then swing back.
    if (cam.assistDown) { cam.assistDown = false; cam.assistUntil = performance.now() + CAM.assistHold; }
    return;
  }
  cam.assistDown = true;
  cam.assistUntil = Infinity;
  const want = down.some((id) => ASSIST_VIEW[id] === "back") ? "back" : "top";
  if (cam.assist === want) return;
  // Already in sight from where the model is? (back: its -Z toward you; top: its +Y toward you)
  const facing = va.set(0, want === "back" ? 0 : 1, want === "back" ? -1 : 0).applyQuaternion(cam.held).z;
  if (facing > 0.35) { if (!cam.assist) cam.assistDown = false; return; }
  cam.assist = want;
  dirty = true;
}

// Drag to spin (decal grabs are stopped before they get here), flick for inertia.
const spinAxis = new THREE.Vector3();
function spinBy(dx, dy) {
  const ang = Math.hypot(dx, dy) * CAM.spinPerPx;
  if (ang < 1e-6) return;
  spinAxis.set(dy, dx, 0).normalize();
  cam.held.premultiply(qb.setFromAxisAngle(spinAxis, ang)).normalize();
  dirty = true;
}
renderer.domElement.addEventListener("pointerdown", (e) => {
  if (e.button !== 0) return;
  cam.dragging = true; cam.spun = false; cam.settle = null; cam.manual = true;
  cam.spin.set(0, 0, 0);
  cam.last = { x: e.clientX, y: e.clientY };
  cam.trail = [{ x: e.clientX, y: e.clientY, t: e.timeStamp }];
  try { renderer.domElement.setPointerCapture(e.pointerId); } catch {}
});
renderer.domElement.addEventListener("pointermove", (e) => {
  if (!cam.dragging || !cam.last) return;
  spinBy(e.clientX - cam.last.x, e.clientY - cam.last.y);
  cam.last = { x: e.clientX, y: e.clientY };
  for (const c of e.getCoalescedEvents?.() ?? []) cam.trail.push({ x: c.clientX, y: c.clientY, t: c.timeStamp });
  if (cam.trail[cam.trail.length - 1]?.t !== e.timeStamp) cam.trail.push({ x: e.clientX, y: e.clientY, t: e.timeStamp });
  while (cam.trail.length > 2 && e.timeStamp - cam.trail[0].t > 120) cam.trail.shift();
});
const endSpin = (e) => {
  if (!cam.dragging) return;
  cam.dragging = false;
  // Flick speed from the last ~100 ms of pointer samples (event times, so slow frames don't matter).
  const tr = cam.trail ?? [], end = tr[tr.length - 1];
  cam.spin.set(0, 0, 0);
  if (end && e.timeStamp - end.t < 80) {
    const from = tr.find((s) => end.t - s.t <= 100) ?? tr[0];
    const dt = (end.t - from.t) / 1000;
    if (dt > 0.008) cam.spin.set(end.y - from.y, end.x - from.x, 0).multiplyScalar(CAM.spinPerPx / dt);
  }
  cam.spun = true;
};
renderer.domElement.addEventListener("pointerup", endSpin);
renderer.domElement.addEventListener("pointercancel", endSpin);
renderer.domElement.addEventListener("wheel", (e) => {
  e.preventDefault();
  cam.zoom = Math.min(1.8, Math.max(0.55, cam.zoom * Math.exp(e.deltaY * 0.001)));
  dirty = true;
}, { passive: false });
function resetView() {
  cam.spin.set(0, 0, 0); cam.spun = false; cam.zoom = 1; cam.assist = null;
  settleOn("front", CAM.snapTau);
}
renderer.domElement.addEventListener("dblclick", (e) => { if (!pick(e)) resetView(); });

/** Model box corners around its centre (for framing), once the model has loaded. */
function measureModel(root) {
  const box = new THREE.Box3().setFromObject(root);
  box.getCenter(cam.center);
  const { min, max } = box;
  cam.corners = [];
  for (const x of [min.x, max.x]) for (const y of [min.y, max.y]) for (const z of [min.z, max.z]) cam.corners.push(new THREE.Vector3(x, y, z).sub(cam.center));
}
const cv = new THREE.Vector3();
function frameDistance(q) {
  const tv = Math.tan((camera.fov * DEG) / 2), th = tv * camera.aspect;
  let d = 0.1;
  for (const c of cam.corners) {
    cv.copy(c).applyQuaternion(q);
    d = Math.max(d, cv.z + CAM.margin * Math.max(Math.abs(cv.x) / th, Math.abs(cv.y) / tv));
  }
  return d;
}

/** Per frame: inertia, settling, assist, then pose the model and frame it. */
function stepCamera(now, dt) {
  if (!modelRoot) return;
  if (!cam.dragging && cam.spun) {
    const w = cam.spin.length();
    if (w > 0.02) {
      cam.held.premultiply(qb.setFromAxisAngle(spinAxis.copy(cam.spin).normalize(), w * dt)).normalize();
      cam.spin.multiplyScalar(Math.exp(-dt / CAM.friction));
      dirty = true;
    }
    if (w < CAM.snapSpeed) {
      const v = nearestView(cam.held, CAM.snapDeg);
      if (v) { cam.spin.set(0, 0, 0); settleOn(v, CAM.snapTau); }
      if (v || w <= 0.02) cam.spun = false;
    }
  }
  if (cam.settle && !cam.dragging) {
    cam.held.slerp(cam.settle, 1 - Math.exp(-dt / cam.settleTau));
    if (cam.held.angleTo(cam.settle) < 0.002) { cam.held.copy(cam.settle); cam.settle = null; }
    dirty = true;
  }
  // Back-button assist: in while pressed, out a moment after the last press.
  const wantW = cam.assist && now <= cam.assistUntil ? 1 : 0;
  if (Math.abs(cam.assistW - wantW) > 1e-3) { cam.assistW += (wantW - cam.assistW) * (1 - Math.exp(-dt / CAM.assistTau)); dirty = true; }
  else cam.assistW = wantW;
  if (!wantW && cam.assistW === 0) cam.assist = null;
  const goal = qa.copy(cam.held);
  if (cam.assist) goal.slerp(SNAPS[cam.assist], cam.assistW * cam.assistW * (3 - 2 * cam.assistW));
  // Follow arrives in small steps: a hint of smoothing hides the jitter without lag.
  const live = camPrefs.follow && now - cam.at < 600 && !cam.dragging;
  const turned = cam.shown.angleTo(goal) > 1e-5;
  if (turned) cam.shown.slerp(goal, live ? 1 - Math.exp(-dt / 0.03) : 1);
  if (turned || !modelRoot.userData.smartCam) {
    modelRoot.userData.smartCam = true;
    modelRoot.quaternion.copy(cam.shown);
    modelRoot.position.copy(cam.center).applyQuaternion(cam.shown).negate(); // turn about its centre
    modelRoot.updateMatrixWorld(true);
    setDesignRoot(modelRoot.matrixWorld);
    dirty = true;
  }
  // Framing: ease toward the distance that fits this orientation (zoom on top).
  const want = frameDistance(cam.shown) * cam.zoom;
  if (Math.abs(cam.dist - want) > 1e-5) {
    cam.dist += (want - cam.dist) * (1 - Math.exp(-dt / 0.25));
    dirty = true;
  }
  if (camera.position.z !== cam.dist) { camera.position.set(0, 0, cam.dist); camera.lookAt(0, 0, 0); }
}

// Camera button + popover: smart follow, show pressed back buttons, recentre.
const camBtn = document.getElementById("follow-btn");
document.getElementById("recentre-btn")?.setAttribute("hidden", "");
const camPop = document.createElement("div");
camPop.className = "cam-pop";
camPop.hidden = true;
host.append(camPop);
document.head.append(Object.assign(document.createElement("style"), { textContent: `
.view3d .cam-pop { position: absolute; top: 62px; right: 16px; z-index: 5; width: 280px; padding: 14px 16px 12px; display: grid; gap: 12px;
  border-radius: var(--md-shape-lg, 16px); background: var(--md-surface-container, #211f26); color: var(--md-on-surface, #e6e0e9);
  box-shadow: var(--md-elev-2, 0 2px 6px rgba(0,0,0,.35)); transform-origin: top right; animation: cam-pop-in 160ms cubic-bezier(.2,0,0,1); }
@keyframes cam-pop-in { from { opacity: 0; transform: scale(.94) translateY(-6px); } }
.view3d .cam-pop .switch { display: flex; align-items: center; justify-content: space-between; gap: 12px; font: 400 14px/20px var(--md-font, system-ui); }
.view3d .cam-pop .switch small { display: block; font-size: 12px; line-height: 16px; opacity: .72; }
.view3d .cam-pop .cam-row { display: flex; gap: 8px; align-items: center; justify-content: space-between; border-top: 1px solid var(--md-outline-variant, #49454f); padding-top: 10px; }
.view3d .cam-pop .cam-row small { font: 400 12px/16px var(--md-font, system-ui); color: var(--md-on-surface-variant, #cac4d0); }
[data-look="steam"] .view3d .cam-pop { border-radius: 4px; background: var(--st-panel, #23262e); color: var(--st-text-2, #dcdedf); box-shadow: 0 12px 32px rgba(0,0,0,.55); }
[data-look="steam"] .view3d .cam-pop .cam-row { border-color: var(--st-line, rgba(255,255,255,.07)); }
[data-look="steam"] .view3d .cam-pop .cam-row small { color: var(--st-mute, #8b929a); }
` }));
function renderCamPop() {
  camPop.innerHTML = `
    <label class="switch"><input type="checkbox" data-k="follow" ${camPrefs.follow ? "checked" : ""}>
      <span>Smart follow<small>Turn your controller and the model turns with it. Put it down and it settles.</small></span></label>
    <label class="switch"><input type="checkbox" data-k="assist" ${camPrefs.assist ? "checked" : ""}>
      <span>Show pressed back buttons<small>Swings round to the paddles, bumpers or triggers you press.</small></span></label>
    <div class="cam-row"><small>Drag to spin, double-click to reset.</small><button class="ghost" data-recentre>Recentre</button></div>`;
}
camPop.addEventListener("change", (e) => {
  const k = e.target.dataset?.k;
  if (!k) return;
  camPrefs[k] = e.target.checked;
  store.set("studio.camera", JSON.stringify(camPrefs));
  if (k === "follow") applyFollow();
  if (k === "assist" && !camPrefs.assist) cam.assistUntil = 0;
});
camPop.addEventListener("click", (e) => { if (e.target.closest("[data-recentre]")) resetView(); });
// Pose tracking (the gyro) is on only while smart follow is on and the view is live.
let trackingOn = null;
function syncTracking(force = false) {
  const on = !!camPrefs.follow && viewLive();
  if (on === trackingOn && !force) return;
  trackingOn = on;
  invoke("set_pose_tracking", { on }).catch(() => {});
}
function applyFollow() {
  cam.havePrev = false;
  syncTracking(true);
  camBtn.classList.toggle("on", camPrefs.follow);
}
camBtn.title = "Camera: smart follow, back buttons, recentre";
camBtn.setAttribute("aria-haspopup", "dialog");
camBtn.addEventListener("click", (e) => { e.stopPropagation(); camPop.hidden = !camPop.hidden; if (!camPop.hidden) renderCamPop(); });
document.addEventListener("pointerdown", (e) => { if (!camPop.hidden && !camPop.contains(e.target) && !camBtn.contains(e.target)) camPop.hidden = true; });
document.addEventListener("keydown", (e) => { if (e.key === "Escape") camPop.hidden = true; });
applyFollow();
// Re-ask now and then: the app may have started before the controller was connected.
setInterval(() => { if (camPrefs.follow && viewLive()) syncTracking(true); }, 5000);

function frame() {
  // Not live (another page, or the window hidden): the loop stops; wakeView() restarts it.
  // `dirty` stays set, and dt is clamped, so the view catches up on the first visible frame.
  if (!viewLive()) { loopOn = false; return; }
  const now = performance.now();
  const dt = Math.min(0.05, (now - lastFrameAt) / 1000);
  lastFrameAt = now;
  // A moving look (e.g. falling code): redraw at up to 30 fps, only while the view is shown.
  if (designs?.animated && now - lastAnimAt >= 33) { designs.tick(now / 1000); lastAnimAt = now; dirty = true; }
  for (const u of sticks) if (u.motion?.update(u.input, dt)) dirty = true;
  // Trackpad wisps: each returns true while it is still visible or moving.
  for (const [name, touch, click, x, y, z] of PADS) {
    const w = wisps.get(name);
    if (w?.step(now, dt, !!states[touch]?.touched, !!states[click]?.pressed, lastAxes?.[x] ?? 0, lastAxes?.[y] ?? 0, lastAxes?.[z] ?? 0)) dirty = true;
  }
  try { if (motion?.update(dt)) dirty = true; } catch (e) { console.warn("motion.update", e); motion = null; }
  stepCamera(now, dt);
  if (dirty) {
    renderView();
    fps.sample(now);
    dirty = false;
    gpu.drawn = true;
    if (gpu.t0) rebuilt();
  }
  try { updateDecalOverlay(); } catch (e) { console.warn("decal overlay", e); }
  requestAnimationFrame(frame);
}

// ---------- giving the GPU back while the view is unused ----------
// After RELEASE_MS off screen (another page, or the window hidden), everything the view holds on the
// GPU goes: render targets, environments, textures, geometry buffers and compiled shaders are
// disposed, then the WebGL context itself is dropped (WEBGL_lose_context), which is what makes the
// GPU process hand the memory back. The scene graph and every setting (camera and spin, zoom,
// quality, look, decals, follow, LED, stick feel) stay in JS, so showing the view again only restores
// the context, re-renders the two environments and lets three.js upload the rest on the next frame.
// Until that frame is drawn, the last frame before the release (kept as a small image) stands in for
// the canvas, or, if the view was never drawn, the "Loading the 3D controller" line.
// No renderer.dispose(): it would unhook three.js's own context-restore handler. Losing the context
// frees the same memory, and disposing every resource first keeps three's bookkeeping clean.
const RELEASE_MS = 60000;
const gpu = { released: false, timer: 0, restoring: null, drawn: false, still: null, t0: 0, rebuildMs: null, stillUsed: false };
const stillImg = document.createElement("img");
stillImg.alt = "";
stillImg.hidden = true;
stillImg.style.cssText = "position:absolute;inset:0;width:100%;height:100%;pointer-events:none;transition:opacity 140ms ease-out";
renderer.domElement.after(stillImg);

function scheduleRelease() { if (!gpu.released && !gpu.timer) gpu.timer = setTimeout(releaseGpu, RELEASE_MS); }
function cancelRelease() { clearTimeout(gpu.timer); gpu.timer = 0; }

/** Dispose a material and the textures it uses (maps, ShaderMaterial uniforms, designs.js uniforms). */
function disposeMaterial(m, seen) {
  if (!m || seen.has(m)) return;
  seen.add(m);
  const tex = (t) => { if (t?.isTexture && !seen.has(t)) { seen.add(t); t.dispose(); } };
  const scan = (o) => {
    for (const v of Object.values(o ?? {})) {
      tex(v);
      if (v && typeof v === "object" && "value" in v) { tex(v.value); if (Array.isArray(v.value)) v.value.forEach(tex); }
    }
  };
  scan(m); scan(m.uniforms); scan(m.userData?.design);
  m.dispose();
}

function releaseGpu() {
  gpu.timer = 0;
  if (gpu.released || gpu.restoring || viewLive()) return;
  if (!modelRoot || !designs) { scheduleRelease(); return; } // still loading: try again later
  const gl = renderer.getContext();
  if (gl.isContextLost()) return;
  // Keep the last frame for the placeholder (drawn now, read back before the buffer is presented).
  gpu.still = null;
  if (gpu.drawn) {
    try {
      renderView();
      renderer.domElement.toBlob((b) => { if (gpu.released) gpu.still = b; }, "image/webp", 0.9);
    } catch {}
  }
  const seen = new Set();
  scene.traverse((o) => {
    o.geometry?.dispose();
    for (const m of [o.material].flat()) disposeMaterial(m, seen);
  });
  disposeTargets();
  if (post.mats) { for (const m of Object.values(post.mats)) disposeMaterial(m, seen); post.mats = null; }
  fsGeo.dispose();
  for (const m of [shadow.depthMat, shadow.blurMat]) disposeMaterial(m, seen);
  shadow.rt?.dispose(); shadow.rt2?.dispose();
  designs.releaseGpu();
  studioEnv.dispose();
  decalTexture()?.dispose();
  releaseSharedTextures();
  for (const k of ["LTC_FLOAT_1", "LTC_FLOAT_2", "LTC_HALF_1", "LTC_HALF_2"]) THREE.UniformsLib[k]?.dispose?.();
  renderer.renderLists.dispose();
  gpu.released = true;
  renderer.forceContextLoss();
}

/** Back on screen: restore the context, remake the environments; the next frame uploads the rest. */
function restoreGpu() {
  if (gpu.restoring) return gpu.restoring;
  gpu.t0 = performance.now();
  gpu.rebuildMs = null;
  // Placeholder: the last frame, else the loading line.
  gpu.stillUsed = !!gpu.still;
  if (gpu.still) {
    stillImg.src = URL.createObjectURL(gpu.still);
    stillImg.style.opacity = "1";
    stillImg.hidden = false;
  } else host.classList.remove("loaded");
  const canvas = renderer.domElement;
  gpu.restoring = new Promise((resolve) => {
    // three.js re-initialises itself in its own listener, which was added first.
    canvas.addEventListener("webglcontextrestored", () => { clearTimeout(retry); resolve(); }, { once: true });
    renderer.forceContextRestore();
    const retry = setTimeout(() => { console.warn("3D view: context not restored yet, asking again"); renderer.forceContextRestore(); }, 3000);
  }).then(() => {
    studioEnv = makeStudioEnv();
    scene.environment = studioEnv.texture;
    designs.restoreGpu(studioEnv.texture); // relights the current look (a design may bring its own environment)
    gpu.released = false;
    gpu.restoring = null;
    fps.reset(performance.now()); // the first frames compile shaders: not a reason to lower the quality
    dirty = true;
    wakeView();
  });
  return gpu.restoring;
}

/** The first frame after a rebuild is on screen: drop the placeholder. */
function rebuilt() {
  gpu.rebuildMs = Math.round(performance.now() - gpu.t0);
  gpu.t0 = 0;
  host.classList.add("loaded");
  if (!stillImg.hidden) {
    stillImg.style.opacity = "0";
    setTimeout(() => {
      URL.revokeObjectURL(stillImg.src);
      stillImg.removeAttribute("src");
      stillImg.hidden = true;
    }, 160);
  }
  gpu.still = null;
}

applyQuality(savedQuality() ?? savedQuality(true) ?? "high");
wakeView();

const api = {
  onPick: null,
  update(s) {
    states = s;
    paint();
    drive();
    checkAssist();
  },
  axes(a) {
    const at = performance.now();
    for (const [name, x, y] of [["L3", a.lx, a.ly], ["R3", a.rx, a.ry]]) {
      const inp = parts.get(name)?.pivot?.userData.input;
      if (inp && (inp.x !== (x ?? 0) || inp.y !== (y ?? 0))) Object.assign(inp, { x: x ?? 0, y: y ?? 0, at });
    }
    if (lastAxes?.lt !== a.lt || lastAxes?.rt !== a.rt) { lastAxes = a; drive(); checkAssist(); paint(); } else lastAxes = a;
    dirty = true;
  },
  /** Stick motions for Settings: [{ id, name, summary }], native first. */
  async stickFeels() {
    return (await Promise.all(STICK_FEELS.map((id) => import(`./sticks/${id}.js`).then((m) => m.meta).catch(() => null)))).filter(Boolean);
  },
  get stickFeel() { return stickFeel; },
  setStickFeel: loadStickFeel,
  view(name) {
    if (!SNAPS[name]) return;
    cam.manual = true; cam.spun = false; cam.spin.set(0, 0, 0);
    settleOn(name, CAM.snapTau);
  },
  /** Your own plain colours: { shell, buttons, finish } (any of them). */
  skin(s) {
    const patch = {};
    for (const n of PART_ORDER) {
      const color = n === "Body" ? s.shell : s.buttons;
      patch[n] = { ...(color ? { color } : {}), ...(PLAIN_FINISH[s.finish] ? { finish: s.finish } : {}) };
    }
    return setOwn(patch);
  },
  /** Put on a design or colour preset by id (DESIGNS); null keeps its colours as your own. */
  design(id) { return id ? setDesign(id) : takeOffDesign(); },
  /** Button labels: null (off) or { extended } (bumpers, triggers and grips too). */
  labels: setLabels,
  /** The Steam logo on the Steam button: true (every look) or false (none). */
  steamLogo: setSteamLogo,
  /** What's on now, for the Skin Maker: { spec (designs.js), labels, steamLogo, decals (engine) }. */
  look() { return designs ? { spec: designs.spec, labels: lookState.labels, steamLogo: lookState.steamLogo, decals: decalEngine } : null; },
  decals() { return decalEngine; },
  /** A pose from features/pose.rs: { q: [w, x, y, z], still, flat }. */
  pose(p) {
    const q = p?.q;
    if (!q || q.length < 4 || !q.every(Number.isFinite)) return;
    const now = performance.now();
    stepPose(p, now);
    cam.at = now;
    dirty = true;
  },
  /** Back to the front view (as double-click and the camera popover's Recentre). */
  recentre: resetView,
  /** Smart camera settings: { follow, assist }. */
  get camera() { return { ...camPrefs }; },
  setCamera(patch) {
    Object.assign(camPrefs, patch);
    store.set("studio.camera", JSON.stringify(camPrefs));
    if ("follow" in patch) applyFollow();
  },
  /** Wait for a click on the model to place decal `id` (as the skin sheet's Move button does). */
  placeDecal(id) { placingDecal = id; selDecal = id; renderSkinSheet(); },
  /** Open the Skin sheet, optionally with decal `id` selected (the Skin Maker's "Edit on the 3D controller"). */
  openSkinSheet(id = null) { sheet.hidden = false; if (id != null) selDecal = id; renderSkinSheet(); },
  designs: DESIGNS,
  /** 3D quality: { level, chosen (saved choice or null = automatic), lowered, supported, levels }. */
  get quality() { return qualityInfo(); },
  /** "high" | "balanced" | "low" (saved), or null for automatic. Fires "studio:quality3d". */
  setQuality,
  /** GPU release while unused: { released, rebuildMs (last rebuild, ms), stillUsed, release() (now, if off screen) }. */
  gpu: {
    get released() { return gpu.released; },
    get rebuildMs() { return gpu.rebuildMs; },
    get stillUsed() { return gpu.stillUsed; },
    release() { cancelRelease(); releaseGpu(); return gpu.released; },
  },
};
window.Controller3D = api;

// ---------- the look: one state, painted by designs.js ----------
//   design  id of a design or colour preset (DESIGNS), or null for your own colours in `own`
//   own     { part: { color, finish } }, used when design is null
//   labels  null or { extended }: button labels over parts the look leaves bare
//   steamLogo  true: Valve's Steam logo on the Steam button of every look; false: on none (default true)
// Changing a part's colour or finish while a design is on starts your own colours from the
// design's flat colours (the design comes off).
const lookState = { design: PRESETS[0].id, own: null, labels: null, steamLogo: true };
let flat = {};       // part -> { color, finish } as painted now
let lookToken = 0;
let loadingSkin = false;
let saveTimer = 0;
const cloneFlat = () => Object.fromEntries(Object.entries(flat).map(([k, v]) => [k, { ...v }]));

async function applyLook({ save = true, render = true } = {}) {
  if (!designs) return;
  const token = ++lookToken;
  let spec;
  try { spec = lookState.design ? await designs.load(lookState.design) : customSpec(lookState.own ?? {}); }
  catch (e) {
    console.warn("Couldn't load the design", e);
    lookState.own ??= cloneFlat();
    lookState.design = null;
    spec = customSpec(lookState.own);
  }
  if (token !== lookToken) return;
  flat = designs.apply(spec, { labels: lookState.labels, steamLogo: lookState.steamLogo });
  designs.ready().then((waited) => { if (waited && token === lookToken) lookChanged(); }); // image tiles came in: redraw
  paint();
  if (render) renderSkinSheet();
  publishSkin();
  lookChanged();
  if (save && !loadingSkin) scheduleSave();
}
function setDesign(id) { lookState.design = id; return applyLook(); }
function takeOffDesign() {
  if (!lookState.design) return;
  lookState.own = cloneFlat();
  lookState.design = null;
  return applyLook();
}
/** Change your own colours: { part: { color?, finish? } }. */
function setOwn(patch, opts) {
  if (lookState.design || !lookState.own) lookState.own = cloneFlat();
  lookState.design = null;
  for (const [p, v] of Object.entries(patch)) lookState.own[p] = { ...lookState.own[p], ...v };
  return applyLook(opts);
}
function setLabels(l) { lookState.labels = l ? { extended: !!l.extended } : null; return applyLook(); }
function setSteamLogo(on) { lookState.steamLogo = !!on; return applyLook(); }
function lookChanged() { dirty = true; window.dispatchEvent(new Event("studio:look")); }
function scheduleSave(ms = 400) { clearTimeout(saveTimer); saveTimer = setTimeout(saveSkin, ms); }

// Publish the look's most colourful tone as a seed for dynamic app colours.
function publishSkin() {
  const chroma = (c) => { const h = {}; c.getHSL(h); return h.s * (1 - Math.abs(2 * h.l - 1)); };
  let seed = null, best = -1;
  for (const n of PART_ORDER) {
    if (!flat[n]) continue;
    const c = new THREE.Color(flat[n].color), k = chroma(c);
    if (k > best + 1e-6) { seed = c; best = k; }
  }
  if (seed) window.dispatchEvent(new CustomEvent("studio:skin", { detail: "#" + seed.getHexString() }));
}

// ---------- persistence (features/skins.rs) ----------
// skin.json, version 2:
//   { format: "steam-controller-skin", version: 2, model: credit,
//     design: id | null, parts: { part: { color, finish } }, labels: null | { extended },
//     steamLogo: bool (missing = true),
//     decals: [ decals.js toJSON() ] }
// `parts` is your own colours when design is null, else the design's flat colours (informative).
// Version 1 (custom.js) also kept one picture or glyph per part top in parts[part].image; on load,
// glyphs turn the button labels on and pictures become decals on that part (then it's re-saved).
const EXTENDED_PARTS = ["Lb", "Rb", "Lt", "Rt", "L4", "L5", "R4", "R5"];
async function saveSkin() {
  const data = {
    format: "steam-controller-skin", version: 2, model: MODEL_CREDIT,
    design: lookState.design, parts: lookState.design ? cloneFlat() : lookState.own,
    labels: lookState.labels, steamLogo: lookState.steamLogo, decals: decalEngine?.toJSON() ?? [],
  };
  try { await invoke("save_skin", { json: JSON.stringify(data) }); }
  catch (e) { console.warn("Couldn't save the skin", e); }
}
async function loadSkin() {
  loadingSkin = true;
  let migrate = false;
  try {
    const json = await invoke("load_skin").catch(() => null);
    const data = json ? JSON.parse(json) : null;
    if (data) {
      const own = {}, pictures = [];
      let glyphs = 0, extended = false;
      for (const [key, e] of Object.entries(data.parts ?? {})) {
        const name = /^(shell|body)$/i.test(key) ? "Body" : key;
        if (!PART_ORDER.includes(name) || !e || typeof e !== "object") continue;
        own[name] = { color: normalizeHex(e.color) ?? PRESETS[0].buttons, finish: PLAIN_FINISH[e.finish] ? e.finish : "satin" };
        const im = e.image; // version 1
        if (typeof im?.glyph === "string") { glyphs++; if (EXTENDED_PARTS.includes(name)) extended = true; }
        else if (typeof im?.src === "string") pictures.push({ part: name, im });
      }
      lookState.design = DESIGNS.some((d) => d.id === data.design) ? data.design : null;
      lookState.own = Object.keys(own).length ? own : null;
      if (!lookState.design && !lookState.own) lookState.design = PRESETS[0].id;
      lookState.labels = data.labels ? { extended: !!data.labels.extended } : glyphs ? { extended } : null;
      lookState.steamLogo = data.steamLogo !== false;
      await applyLook({ save: false });
      if (Array.isArray(data.decals) && data.decals.length) await decalEngine.fromJSON(data.decals);
      for (const { part, im } of pictures) {
        try { await decalEngine.addOnPart(part, { src: im.src, name: `${PART_LABELS[part] ?? part} picture` }, im); }
        catch (e) { console.warn(`Couldn't carry over the picture on ${part}`, e); }
      }
      migrate = (data.version ?? 1) < 2;
    } else {
      // First run: carry over the old preset-style skin from localStorage, else Original.
      let old = null;
      try { old = JSON.parse(localStorage.getItem("studio.skin") || "null"); } catch {}
      if (old?.shell) {
        const p = { ...PRESETS[0], ...old };
        lookState.design = null;
        lookState.own = Object.fromEntries(PART_ORDER.map((n) => [n, { color: n === "Body" ? p.shell : p.buttons, finish: p.finish }]));
      }
      await applyLook({ save: false });
    }
  } catch (e) {
    console.warn("Couldn't load the saved skin", e);
    Object.assign(lookState, { design: PRESETS[0].id, own: null, labels: null, steamLogo: true });
    await applyLook({ save: false });
  } finally {
    loadingSkin = false;
  }
  if (migrate) scheduleSave(0);
}

// ---------- decals (decals.js) ----------
function onDecalsChange() {
  lookChanged();
  if (!loadingSkin) scheduleSave(500);
}
/** The controller's surface under a screen point: { point, normal (smooth, world), part, hit } or null. */
function surfaceAt(clientX, clientY) {
  const hit = castAt(clientX, clientY);
  if (!hit?.face) return null;
  const normal = decalEngine.normalAt(hit);
  if (normal.dot(ray.ray.direction) > 0) normal.negate();
  return { point: hit.point, normal, part: hit.object.name, hit };
}
function placeDecalAt(ev) {
  const s = surfaceAt(ev.clientX, ev.clientY);
  if (!s) return; // missed the controller; keep waiting
  decalEngine.place(placingDecal, s.point, s.normal, s.part);
  selDecal = placingDecal;
  placingDecal = null;
  renderer.domElement.style.cursor = "grab";
  renderSkinSheet();
}
async function addDecal(spec) {
  try {
    const id = await decalEngine.add({ width: spec.text != null ? 0.03 : 0.025, ...spec });
    placingDecal = selDecal = id;
    renderSkinSheet();
  } catch (e) { alert(`Couldn't add the decal: ${e.message ?? e}`); }
}
function decalSection() {
  if (!decalEngine) return "";
  const list = decalEngine.list();
  const sel = selDecal != null ? decalEngine.get(selDecal) : null;
  const partName = (n) => esc(PART_LABELS[n] ?? n ?? "");
  const full = list.length >= decalEngine.max ? "disabled" : "";
  const range = (k, label, min, max, step, v, fmt) => `
    <label class="skin-slider"><span>${label}</span><input type="range" data-dc-k="${k}" min="${min}" max="${max}" step="${step}" value="${v}"><output>${fmt(v)}</output></label>`;
  return `
    <div class="skin-pic">
      <div class="skin-row"><span>Pictures and text</span>
        <span class="skin-inline"><button data-dc-text ${full}><span class="icon">title</span>Text</button><button data-dc-pic ${full}><span class="icon">add_photo_alternate</span>Picture</button></span>
      </div>
      ${decalTextOpen ? `<div class="skin-row"><input type="text" data-dc-textval placeholder="Your text" maxlength="40"><input type="color" data-dc-textcol value="#ffffff"><button data-dc-textadd>Add</button></div>` : ""}
      ${placingDecal != null ? `<div class="skin-row hint"><span>Click the controller where it should go (or press and drag).</span><button class="text" data-dc-cancel>Cancel</button></div>` : ""}
      ${list.length ? `<div class="dc-list">${list.map((d) => `<button data-dc="${d.id}" class="${d.id === selDecal ? "on" : ""}">
        <img src="${d.preview}" alt=""><span>${esc(d.name)}${d.position ? "" : " (not placed)"}</span></button>`).join("")}</div>` : `<div class="hint">Stick pictures, logos or text anywhere on the controller. They wrap over curves and across buttons.</div>`}
      ${sel ? `
        ${range("width", "Size", 3, 120, 1, Math.round(sel.width * 1000), (v) => `${v} mm`)}
        ${range("rotate", "Turn", -180, 180, 1, sel.rotate, (v) => `${v}°`)}
        ${range("opacity", "Opacity", 0, 1, 0.01, sel.opacity, (v) => `${Math.round(v * 100)}%`)}
        ${range("glow", "Glow", 0, 2, 0.05, sel.glow, (v) => `${Math.round(v * 100)}%`)}
        ${range("maxAngle", "Wrap", 30, 89, 1, sel.maxAngle, (v) => `${v}°`)}
        <label class="skin-check"><input type="checkbox" data-dc-only ${sel.only ? "checked" : ""} ${sel.part ? "" : "disabled"}> Only on ${sel.part ? partName(sel.part) : "the part it's on"}</label>
        <label class="skin-check"><input type="checkbox" data-dc-flip ${sel.flipX ? "checked" : ""}> Flip the ${sel.content?.text != null ? "text" : "picture"} (mirror image)</label>
        ${sel.position ? `<div class="skin-row"><span class="skin-inline">
          <button data-dc-centre title="Snap to the centre of ${sel.part && sel.part !== "Body" ? partName(sel.part) : "the shell (its centre line)"}"><span class="icon">filter_center_focus</span>Centre</button>
          <button data-dc-mirror ${full} title="Put a mirrored copy on the other side (${sel.part && sel.part !== "Body" ? "the twin part" : "across the centre line"})"><span class="icon">flip</span>Mirror</button></span></div>
        <label class="skin-check"><input type="checkbox" data-dc-mflip ${flipDefault(sel) ? "checked" : ""}> Mirror flips the ${sel.content?.text != null ? "text" : "picture"} too</label>
        <p class="dc-help">Drag it on the controller to move it. Turn it with the round handle or <kbd>Shift</kbd> + drag, size it from a corner or with the wheel. Arrow keys nudge it, <kbd>[</kbd> <kbd>]</kbd> turn it, <kbd>Alt</kbd> moves it without snapping.</p>` : ""}
        <div class="skin-row"><span class="skin-inline">
          <button data-dc-move title="Click the controller to put it somewhere else"><span class="icon">open_with</span>Move</button>
          <button class="icon-btn" data-dc-up title="Bring forward"><span class="icon">arrow_upward</span></button>
          <button class="icon-btn" data-dc-down title="Send back"><span class="icon">arrow_downward</span></button></span>
          <button class="text" data-dc-del>Delete</button></div>` : ""}
    </div>`;
}
let decalTextOpen = false;
const decalFile = document.createElement("input");
decalFile.type = "file";
decalFile.accept = "image/*";
decalFile.hidden = true;
document.body.append(decalFile);
decalFile.addEventListener("change", () => {
  const f = decalFile.files?.[0];
  if (f) addDecal({ src: f, name: f.name.replace(/\.[^.]+$/, "").slice(0, 30) });
});

// ---------- skin sheet (floating button + panel on the 3D view) ----------
const fab = document.createElement("button");
fab.className = "skin-fab";
fab.innerHTML = '<span class="icon">palette</span>Skin';
const sheet = document.createElement("div");
sheet.className = "skin-sheet";
sheet.hidden = true;
host.append(fab, sheet);
fab.addEventListener("click", () => { sheet.hidden = !sheet.hidden; renderSkinSheet(); });

let skinPart = "Body";
let labelsExtended = false;
const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
const cap = (s) => s[0].toUpperCase() + s.slice(1);

function renderSkinSheet() {
  if (sheet.hidden) return;
  if (!designs) { sheet.innerHTML = `<div class="skin-row"><h3>Skin</h3></div><p class="hint">Loading the 3D controller…</p>`; return; }
  const cur = flat[skinPart] ?? { color: PRESETS[0].buttons, finish: "satin" };
  const partList = PART_ORDER.filter((n) => n === "Body" || parts.has(n));
  const labelsOn = !!lookState.labels;
  if (labelsOn) labelsExtended = lookState.labels.extended;
  sheet.innerHTML = `
    <div class="skin-row"><h3>Skin</h3><button class="icon-btn" data-close title="Close"><span class="icon">close</span></button></div>
    <div class="control-label">Designs</div>
    <div class="skin-designs">
      ${DESIGNS.filter((d) => !d.plain).map((d) => `<button data-design="${d.id}" class="${lookState.design === d.id ? "on" : ""}" title="${esc(d.name)}">
        <img src="${d.thumb}" alt="" loading="lazy"><span>${esc(d.name)}</span></button>`).join("")}
    </div>
    <div class="control-label">Colours</div>
    <div class="skin-presets">
      ${PRESETS.map((p) => `<button data-design="${p.id}" class="${lookState.design === p.id ? "on" : ""}">
        <span class="swatch" style="--a:${p.shell};--b:${p.buttons}"></span>${p.name}</button>`).join("")}
    </div>
    <div class="skin-row"><span>Part</span>
      <select data-part>${partList.map((n) => `<option value="${n}" ${n === skinPart ? "selected" : ""}>${esc(PART_LABELS[n] ?? n)}</option>`).join("")}</select>
    </div>
    <div class="skin-row"><span>Colour</span>
      <span class="skin-inline">${skinPart !== "Body" ? `<button class="text" data-all title="Use this colour and finish on every button">All buttons</button>` : ""}
      <input type="color" data-color value="${cur.color}"></span>
    </div>
    <div>
      <div class="control-label">Finish</div>
      <div class="seg" data-finish>
        ${Object.keys(PLAIN_FINISH).map((f) => `<button data-f="${f}" class="${cur.finish === f ? "on" : ""}">${cap(f)}</button>`).join("")}
      </div>
    </div>
    ${lookState.design && !PRESETS.some((p) => p.id === lookState.design) ? `<p class="hint">Changing a colour or finish turns the design into plain colours you can edit.</p>` : ""}
    ${decalSection()}
    <div class="skin-row"><span>Label the buttons</span>
      <span class="skin-inline">${labelsOn ? `<button class="text" data-unlabel>Remove</button>` : `<button data-label><span class="icon">text_fields</span>Label</button>`}</span>
    </div>
    <label class="skin-check"><input type="checkbox" data-ext ${labelsExtended ? "checked" : ""}> Bumpers, triggers and grips too</label>
    <label class="skin-row" title="On: every design and colour gets Valve's Steam logo on the Steam button. Off: no design shows it."><span>Steam logo on the Steam button</span>
      <input type="checkbox" role="switch" data-steamlogo ${lookState.steamLogo ? "checked" : ""}></label>
    <p class="skin-credit">3D model: ${esc(MODEL_CREDIT.replace("CC BY-NC-SA 4.0", ""))}<a href="https://creativecommons.org/licenses/by-nc-sa/4.0/" target="_blank">CC BY-NC-SA 4.0</a>. Your pictures stay yours.</p>`;
}

sheet.addEventListener("click", async (e) => {
  const t = e.target;
  if (t.closest("[data-close]")) { sheet.hidden = true; return; }
  if (!designs) return;
  if (decalEngine) {
    if (t.closest("[data-dc-pic]")) { decalFile.value = ""; decalFile.click(); return; }
    if (t.closest("[data-dc-text]")) { decalTextOpen = !decalTextOpen; renderSkinSheet(); sheet.querySelector("[data-dc-textval]")?.focus(); return; }
    if (t.closest("[data-dc-textadd]")) {
      const text = sheet.querySelector("[data-dc-textval]")?.value.trim();
      if (!text) return;
      decalTextOpen = false;
      await addDecal({ text, color: sheet.querySelector("[data-dc-textcol]")?.value ?? "#ffffff", outline: "rgba(0,0,0,0.35)" });
      return;
    }
    if (t.closest("[data-dc-cancel]")) { const id = placingDecal; placingDecal = null; if (!decalEngine.get(id)?.position) { decalEngine.remove(id); selDecal = null; } renderSkinSheet(); return; }
    const pick = t.closest("[data-dc]");
    if (pick) { selDecal = +pick.dataset.dc; if (!decalEngine.get(selDecal)?.position) placingDecal = selDecal; renderSkinSheet(); return; }
    if (t.closest("[data-dc-move]")) { placingDecal = selDecal; renderSkinSheet(); return; }
    if (t.closest("[data-dc-centre]")) { decalEngine.centre(selDecal); renderSkinSheet(); return; }
    if (t.closest("[data-dc-mirror]")) { await mirrorDecal(); return; }
    if (t.closest("[data-dc-up]")) { decalEngine.reorder(selDecal, 1); renderSkinSheet(); return; }
    if (t.closest("[data-dc-down]")) { decalEngine.reorder(selDecal, -1); renderSkinSheet(); return; }
    if (t.closest("[data-dc-del]")) { decalEngine.remove(selDecal); if (placingDecal === selDecal) placingDecal = null; selDecal = null; renderSkinSheet(); return; }
  }
  const des = t.closest("[data-design]");
  if (des) { await setDesign(des.dataset.design); return; }
  const fb = t.closest("[data-f]");
  if (fb) { await setOwn({ [skinPart]: { finish: fb.dataset.f } }); return; }
  if (t.closest("[data-all]")) {
    const c = flat[skinPart];
    await setOwn(Object.fromEntries(PART_ORDER.filter((n) => n !== "Body").map((n) => [n, { ...c }])));
    return;
  }
  if (t.closest("[data-label]")) { await setLabels({ extended: labelsExtended }); return; }
  if (t.closest("[data-unlabel]")) { await setLabels(null); return; }
});
sheet.addEventListener("input", (e) => {
  const t = e.target;
  if (t.dataset.dcK && decalEngine && selDecal != null) {
    const k = t.dataset.dcK, v = +t.value;
    decalEngine.update(selDecal, { [k]: k === "width" ? v / 1000 : v });
    const out = t.parentElement.querySelector("output");
    if (out) out.textContent = k === "width" ? `${v} mm` : k === "rotate" || k === "maxAngle" ? `${v}°` : `${Math.round(v * 100)}%`;
    return;
  }
  if (t.matches("[data-dc-only]") && decalEngine && selDecal != null) {
    const d = decalEngine.get(selDecal);
    decalEngine.update(selDecal, { only: t.checked ? d.part : null });
    return;
  }
  if (t.matches("[data-dc-flip]") && decalEngine && selDecal != null) { decalEngine.update(selDecal, { flipX: t.checked }); return; }
  if (t.matches("[data-dc-mflip]")) { mirrorFlip = t.checked; return; }
  if (t.matches("[data-color]")) setOwn({ [skinPart]: { color: t.value } }, { render: false });
});
sheet.addEventListener("change", (e) => {
  const t = e.target;
  if (t.matches("[data-part]")) { skinPart = t.value; renderSkinSheet(); }
  if (t.matches("[data-color]")) renderSkinSheet();
  if (t.matches("[data-steamlogo]")) { setSteamLogo(t.checked); return; }
  if (t.matches("[data-ext]")) {
    labelsExtended = t.checked;
    if (lookState.labels) setLabels({ extended: labelsExtended });
  }
});

// ---------- decal direct manipulation (decals phase 4) ----------
// While the Skin sheet is open (or a decal waits to be placed), the selected decal shows its
// outline, a turn handle above it and size handles at its corners, and:
//   drag the decal        move it over the surface (it wraps and follows the curve)
//   Shift + drag          turn it                 wheel over it      size it (Shift + wheel: turn)
//   drag the round handle turn it (Shift: 15° steps)   drag a corner   size it
//   click another decal   select it               Esc                cancel a drag, then deselect
//   arrow keys            nudge 0.5 mm (Shift: 2 mm)    [ ]   turn 5° (Shift: 15°)    + -   size
// A press that isn't on a decal still orbits the camera: grabs are taken in the capture phase on
// the host and stopped there, so OrbitControls never sees them (no enable/disable juggling).
// Moving on the shell snaps to the centre line, and on a button to its centre; hold Alt to move freely.
const DC_SNAP_MM = 1.6;
const dcStyle = document.createElement("style");
dcStyle.textContent = `
  .dc-overlay { position: absolute; inset: 0; width: 100%; height: 100%; pointer-events: none; overflow: visible; z-index: 2; }
  .dc-overlay .dc-frame { fill: none; stroke: var(--md-primary, #d0bcff); stroke-width: 1.5; }
  .dc-overlay .dc-frame.snapped { stroke: var(--md-tertiary, #efb8c8); stroke-dasharray: 5 3; }
  .dc-overlay .dc-halo { fill: none; stroke: rgba(0, 0, 0, 0.45); stroke-width: 3.5; }
  .dc-overlay .dc-stem { stroke: var(--md-primary, #d0bcff); stroke-width: 1.5; }
  .dc-overlay .dc-h { pointer-events: auto; fill: var(--md-surface, #141218); stroke: var(--md-primary, #d0bcff); stroke-width: 2; }
  .dc-overlay .dc-rot { cursor: grab; }
  .dc-overlay .dc-h:hover { fill: var(--md-primary, #d0bcff); }
  .dc-overlay .dc-guide { stroke: var(--md-tertiary, #efb8c8); stroke-width: 1.2; stroke-dasharray: 3 4; }
  .dc-hud { position: absolute; z-index: 3; pointer-events: none; padding: 3px 8px; border-radius: 8px; font: 500 12px/1.4 var(--md-font, system-ui);
    background: var(--md-inverse-surface, #e6e0e9); color: var(--md-inverse-on-surface, #322f35); transform: translate(-50%, -100%); white-space: nowrap; }
  .skin-sheet .dc-help { font-size: 12px; line-height: 1.45; color: var(--md-on-surface-variant, #cac4d0); margin: 2px 0 0; }
  .skin-sheet .dc-help kbd { font: 500 11px/1 var(--md-font, system-ui); padding: 1px 5px; border-radius: 4px; border: 1px solid color-mix(in srgb, currentColor 35%, transparent); }
`;
document.head.append(dcStyle);
const SVGNS = "http://www.w3.org/2000/svg";
const svgEl = (tag, attrs = {}) => { const e = document.createElementNS(SVGNS, tag); for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v); return e; };
const dcSvg = svgEl("svg", { class: "dc-overlay" });
const dcGuide = svgEl("line", { class: "dc-guide" });
const dcHalo = svgEl("polygon", { class: "dc-halo" });
const dcFrame = svgEl("polygon", { class: "dc-frame" });
const dcStem = svgEl("line", { class: "dc-stem" });
const dcRot = svgEl("circle", { class: "dc-h dc-rot", r: 6 });
const dcCorners = [0, 1, 2, 3].map((i) => svgEl("rect", { class: "dc-h", width: 9, height: 9, rx: 2, "data-corner": i }));
dcRot.append(svgEl("title"));
dcRot.firstChild.textContent = "Drag to turn (Shift: 15° steps)";
dcSvg.append(dcGuide, dcHalo, dcFrame, dcStem, dcRot, ...dcCorners);
dcSvg.style.display = "none";
const dcHud = document.createElement("div");
dcHud.className = "dc-hud";
dcHud.hidden = true;
host.append(dcSvg, dcHud);

let dcDrag = null;   // { mode: "move" | "turn" | "size", id, start (snapshot), centre, off, a0, r0, sgn, moved, guide }
let dcSnapped = false;
let dcHudTimer = 0;
const dcActive = () => !!decalEngine && !!modelRoot && (placingDecal != null || !sheet.hidden);
/** World point -> px in the host. */
function toScreen(v) {
  const p = v.clone().project(camera), c = renderer.domElement.getBoundingClientRect(), h = host.getBoundingClientRect();
  return { x: (p.x + 1) / 2 * c.width + c.left - h.left, y: (1 - p.y) / 2 * c.height + c.top - h.top };
}
const hostXY = (e) => { const h = host.getBoundingClientRect(); return { x: e.clientX - h.left, y: e.clientY - h.top }; };
const facesCamera = (f) => f.normal.dot(camera.position.clone().sub(f.centre)) >= 0;
function showHud(text, id) {
  const f = decalEngine.outline(id);
  if (!f) return;
  const at = toScreen(f.top);
  dcHud.textContent = text;
  dcHud.style.left = `${at.x}px`;
  dcHud.style.top = `${at.y - 34}px`;
  dcHud.hidden = false;
  clearTimeout(dcHudTimer);
  if (!dcDrag) dcHudTimer = setTimeout(() => (dcHud.hidden = true), 900);
}
let dcLastKey = "";
/** Runs at the end of each live frame(). */
function updateDecalOverlay() {
  const f = dcActive() && selDecal != null && placingDecal == null ? decalEngine.outline(selDecal) : null;
  if (!f) { if (dcSvg.style.display !== "none") dcSvg.style.display = "none"; dcLastKey = ""; return; }
  const cs = f.corners.map(toScreen), c = toScreen(f.centre), top = toScreen(f.top);
  const facing = facesCamera(f); // on the far side (the back, seen from the front): outline only
  const g = dcDrag?.guide;
  const key = cs.map((p) => `${p.x.toFixed(1)},${p.y.toFixed(1)}`).join(" ") + facing + dcSnapped + (g ? "g" : "");
  if (key === dcLastKey) return;
  dcLastKey = key;
  dcSvg.style.display = "";
  const pts = cs.map((p) => `${p.x},${p.y}`).join(" ");
  dcFrame.setAttribute("points", pts);
  dcHalo.setAttribute("points", pts);
  dcFrame.classList.toggle("snapped", dcSnapped);
  // turn handle: 26 px past the top edge, along the picture's "up" on screen
  let dx = top.x - c.x, dy = top.y - c.y;
  const len = Math.hypot(dx, dy) || 1; dx /= len; dy /= len;
  const rx = top.x + dx * 26, ry = top.y + dy * 26;
  for (const el of [dcRot, dcStem, ...dcCorners]) el.style.display = facing ? "" : "none";
  dcStem.setAttribute("x1", top.x); dcStem.setAttribute("y1", top.y); dcStem.setAttribute("x2", rx); dcStem.setAttribute("y2", ry);
  dcRot.setAttribute("cx", rx); dcRot.setAttribute("cy", ry);
  dcCorners.forEach((r, i) => {
    r.setAttribute("x", cs[i].x - 4.5); r.setAttribute("y", cs[i].y - 4.5);
    // resize cursor along the corner's real diagonal on screen
    const ang = Math.atan2(cs[i].y - c.y, cs[i].x - c.x) * 180 / Math.PI;
    const a = ((ang % 180) + 180) % 180;
    r.style.cursor = a < 22.5 || a >= 157.5 ? "ew-resize" : a < 67.5 ? "nwse-resize" : a < 112.5 ? "ns-resize" : "nesw-resize";
  });
  if (g) {
    const a = toScreen(g[0]), b = toScreen(g[1]);
    dcGuide.setAttribute("x1", a.x); dcGuide.setAttribute("y1", a.y); dcGuide.setAttribute("x2", b.x); dcGuide.setAttribute("y2", b.y);
    dcGuide.style.display = "";
  } else dcGuide.style.display = "none";
}

/** Screen angle (rad, counter-clockwise) of a host point around a centre. */
const screenAngle = (p, c) => Math.atan2(-(p.y - c.y), p.x - c.x);
function startDecalDrag(mode, e) {
  const d = decalEngine.get(selDecal);
  if (!d?.position) return false;
  if (sheet.contains(document.activeElement)) document.activeElement.blur(); // arrow keys now nudge the decal
  const f = decalEngine.outline(selDecal);
  const c = toScreen(f.centre), p = hostXY(e);
  dcDrag = {
    mode, id: selDecal, pointerId: e.pointerId, start: { ...d, position: [...d.position], normal: [...d.normal] },
    centre: c, p0: p, off: { x: p.x - c.x, y: p.y - c.y }, a0: screenAngle(p, c), r0: Math.hypot(p.x - c.x, p.y - c.y) || 1,
    sgn: facesCamera(f) ? 1 : -1, moved: false, guide: null,
  };
  renderer.domElement.style.cursor = mode === "move" ? "move" : mode === "turn" ? "grabbing" : "nwse-resize";
  return true;
}
/** Place while dragging: smoothed normal, plus snapping to the centre line / a button's centre. */
function dragPlace(id, s, free) {
  const d = decalEngine.get(id);
  const W = modelRoot.matrixWorld, inv = new THREE.Matrix4().copy(W).invert();
  const prevN = new THREE.Vector3().fromArray(d.normal).transformDirection(W);
  const n = dcDrag?.moved ? prevN.lerp(s.normal, 0.45).normalize() : s.normal.clone(); // no face-to-face shimmer
  decalEngine.place(id, s.point, n, s.part);
  dcSnapped = false;
  if (dcDrag) dcDrag.guide = null;
  if (free) return;
  const m = s.point.clone().applyMatrix4(inv);
  if (s.part === "Body") {
    if (Math.abs(m.x) * 1000 < DC_SNAP_MM) {
      const nm = n.clone().transformDirection(inv);
      nm.x = 0;
      if (nm.lengthSq() < 1e-6) return;
      nm.normalize();
      const on = decalEngine.surface([0, m.y, m.z], nm.toArray());
      if (!on) return;
      decalEngine.update(id, { position: on.position, normal: nm.toArray() });
      dcSnapped = true;
      if (dcDrag) dcDrag.guide = [new THREE.Vector3(0, on.position[1] + 0.035, on.position[2]).applyMatrix4(W), new THREE.Vector3(0, on.position[1] - 0.035, on.position[2]).applyMatrix4(W)];
    }
  } else {
    const c = decalEngine.partCentre(s.part, n.clone().transformDirection(inv).z < 0 ? -1 : 1);
    if (c && new THREE.Vector3().fromArray(c.position).distanceTo(m) * 1000 < DC_SNAP_MM) {
      decalEngine.update(id, { position: c.position, normal: c.normal });
      dcSnapped = true;
    }
  }
}
function moveDecalDrag(e) {
  const p = hostXY(e), D = dcDrag;
  if (!D.moved && Math.hypot(p.x - D.p0.x, p.y - D.p0.y) < 3) return; // a click, not a drag (yet)
  if (D.mode === "move") {
    const s = surfaceAt(e.clientX - D.off.x, e.clientY - D.off.y);
    if (!s) return; // off the controller: stay at the last good spot
    dragPlace(D.id, s, e.altKey);
    D.moved = true;
    const d = decalEngine.get(D.id);
    const where = PART_LABELS[d.part] ?? d.part ?? "";
    showHud(dcSnapped ? (d.part === "Body" ? "Centre line" : `Centre of ${where}`) : where, D.id);
  } else if (D.mode === "turn") {
    let deg = D.start.rotate + D.sgn * (screenAngle(p, D.centre) - D.a0) * 180 / Math.PI;
    deg = e.shiftKey ? Math.round(deg / 15) * 15 : Math.round(deg);
    decalEngine.update(D.id, { rotate: deg });
    D.moved = true;
    showHud(`${decalEngine.get(D.id).rotate}°`, D.id);
  } else {
    const r = Math.hypot(p.x - D.centre.x, p.y - D.centre.y);
    decalEngine.update(D.id, { width: D.start.width * r / D.r0 });
    D.moved = true;
    showHud(`${Math.round(decalEngine.get(D.id).width * 1000)} mm`, D.id);
  }
  syncDecalSliders();
}
function endDecalDrag(cancel = false) {
  const D = dcDrag;
  if (!D) return;
  dcDrag = null;
  if (cancel) {
    const s = D.start;
    decalEngine.update(D.id, { position: s.position, normal: s.normal, part: s.part, only: s.only, rotate: s.rotate, width: s.width });
  }
  dcSnapped = false;
  clearTimeout(dcHudTimer);
  dcHud.hidden = true;
  dcLastKey = "";
  renderer.domElement.style.cursor = "grab";
  renderSkinSheet();
}
// Presses, in the capture phase on the host: a grab never reaches OrbitControls.
host.addEventListener("pointerdown", (e) => {
  if (!dcActive() || e.button !== 0) return;
  const corner = e.target.closest?.("[data-corner]");
  if (e.target === dcRot || corner) {
    if (startDecalDrag(corner ? "size" : "turn", e)) { e.stopPropagation(); e.preventDefault(); }
    return;
  }
  if (e.target !== renderer.domElement) return;
  const s = surfaceAt(e.clientX, e.clientY);
  if (!s) return; // empty space: orbit as usual
  if (placingDecal != null) {
    // placing (a new decal, or Move): put it here, and keep dragging while the button is down
    decalEngine.place(placingDecal, s.point, s.normal, s.part);
    selDecal = placingDecal;
    placingDecal = null;
    renderSkinSheet();
    startDecalDrag("move", e);
    dcDrag.off = { x: 0, y: 0 };
  } else {
    const id = decalEngine.pickAt(s.point, s.part, 0.04);
    if (id == null) return; // not on a decal: orbit
    if (id !== selDecal) { selDecal = id; renderSkinSheet(); }
    startDecalDrag(e.shiftKey ? "turn" : "move", e);
  }
  e.stopPropagation();
  e.preventDefault();
}, true);
window.addEventListener("pointermove", (e) => { if (dcDrag && e.pointerId === dcDrag.pointerId) moveDecalDrag(e); });
window.addEventListener("pointerup", (e) => { if (dcDrag && e.pointerId === dcDrag.pointerId) endDecalDrag(); });
window.addEventListener("pointercancel", () => endDecalDrag(true));
// Hover: show that a decal can be grabbed (and keep the button tooltip out of the way).
host.addEventListener("pointermove", (e) => {
  if (!dcActive() || dcDrag || e.buttons || e.target !== renderer.domElement || placingDecal != null) return;
  const s = surfaceAt(e.clientX, e.clientY);
  const id = s ? decalEngine.pickAt(s.point, s.part, 0.04) : null;
  if (id == null) return;
  renderer.domElement.style.cursor = id === selDecal ? "move" : "pointer";
  tip.hidden = true;
  if (hovered) { hovered = null; paint(); }
  e.stopPropagation();
}, true);
// Wheel over the selected decal: size it (Shift: turn it). Anywhere else the wheel zooms as usual.
host.addEventListener("wheel", (e) => {
  if (!dcActive() || selDecal == null || placingDecal != null || dcDrag) return;
  const s = surfaceAt(e.clientX, e.clientY);
  if (!s || decalEngine.pickAt(s.point, s.part, 0.04) !== selDecal) return;
  e.preventDefault();
  e.stopPropagation();
  const d = decalEngine.get(selDecal), dy = e.deltaY || e.deltaX;
  if (e.shiftKey) decalEngine.update(selDecal, { rotate: d.rotate + (dy > 0 ? -5 : 5) });
  else decalEngine.update(selDecal, { width: d.width * Math.exp(-Math.max(-200, Math.min(200, dy)) * 0.0012) });
  const n = decalEngine.get(selDecal);
  showHud(e.shiftKey ? `${n.rotate}°` : `${Math.round(n.width * 1000)} mm`, selDecal);
  syncDecalSliders();
}, { capture: true, passive: false });
// Keys, in the window's capture phase: ahead of focusnav.js's arrow-key navigation.
window.addEventListener("keydown", (e) => {
  if (!dcActive() || host.offsetParent === null) return;
  const t = e.target;
  if (t?.matches?.("input:not([type=range]):not([type=checkbox]), select, textarea, [contenteditable='true']")) return;
  if (e.key === "Escape") {
    if (dcDrag) { endDecalDrag(true); e.stopPropagation(); return; }
    if (placingDecal == null && selDecal != null) { selDecal = null; renderSkinSheet(); e.stopPropagation(); }
    return;
  }
  if (selDecal == null || placingDecal != null || dcDrag || e.ctrlKey || e.metaKey || e.altKey) return;
  if (t?.matches?.("input[type=range]") && e.key.startsWith("Arrow")) return; // sliders keep their arrows
  if (e.key.startsWith("Arrow") && t !== sheet && sheet.contains(t)) return; // focus in the sheet: arrows navigate (focusnav)
  const d = decalEngine.get(selDecal);
  if (!d?.position) return;
  const step = e.shiftKey ? 2 : 0.5, k = e.key;
  // arrows move the way they point on screen, whatever the decal's turn
  const inv = new THREE.Matrix4().copy(modelRoot.matrixWorld).invert();
  const axes = { u: new THREE.Vector3().setFromMatrixColumn(camera.matrixWorld, 0).transformDirection(inv).toArray(),
    v: new THREE.Vector3().setFromMatrixColumn(camera.matrixWorld, 1).transformDirection(inv).toArray() };
  if (k === "ArrowLeft") decalEngine.nudge(selDecal, -step, 0, axes);
  else if (k === "ArrowRight") decalEngine.nudge(selDecal, step, 0, axes);
  else if (k === "ArrowUp") decalEngine.nudge(selDecal, 0, step, axes);
  else if (k === "ArrowDown") decalEngine.nudge(selDecal, 0, -step, axes);
  else if (k === "[" || k === "{") decalEngine.update(selDecal, { rotate: d.rotate + (e.shiftKey ? 15 : 5) });
  else if (k === "]" || k === "}") decalEngine.update(selDecal, { rotate: d.rotate - (e.shiftKey ? 15 : 5) });
  else if (k === "+" || k === "=") decalEngine.update(selDecal, { width: d.width * 1.05 });
  else if (k === "-" || k === "_") decalEngine.update(selDecal, { width: d.width / 1.05 });
  else return;
  e.preventDefault();
  e.stopPropagation();
  syncDecalSliders();
}, true);
/** Keep the sheet's Size and Turn sliders in step with direct edits (no full re-render mid-drag). */
function syncDecalSliders() {
  const d = selDecal != null ? decalEngine.get(selDecal) : null;
  if (!d || sheet.hidden) return;
  for (const [k, v, txt] of [["width", Math.round(d.width * 1000), `${Math.round(d.width * 1000)} mm`], ["rotate", Math.round(d.rotate), `${Math.round(d.rotate)}°`]]) {
    const el = sheet.querySelector(`[data-dc-k="${k}"]`);
    if (!el) continue;
    el.value = v;
    el.style.setProperty("--pct", `${((v - +el.min) / (+el.max - +el.min)) * 100}%`);
    const out = el.parentElement.querySelector("output");
    if (out) out.textContent = txt;
  }
}
/** Mirror the selected decal to the other side. Pictures flip by default; text stays readable. */
let mirrorFlip = null; // null: automatic
const flipDefault = (d) => mirrorFlip ?? !(d?.content?.text != null);
async function mirrorDecal() {
  const d = decalEngine.get(selDecal);
  if (!d?.position) return;
  try {
    const id = await decalEngine.mirror(selDecal, { flip: flipDefault(d) });
    if (id != null) selDecal = id;
  } catch (e) { alert(`Couldn't mirror it: ${e.message ?? e}`); }
  renderSkinSheet();
}
