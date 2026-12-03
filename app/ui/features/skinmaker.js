// Skins page ("Skin Maker", pane skinmaker-view): turns the look on the 3D controller, or your own
// pictures, into print-and-cut files for a 3M vinyl skin (face plate, both trackpads and, if you
// want, the back plate), previewed flat and on a 3D controller exactly as it will be cut.
// Engine: ../skinmaker/bake.js. Geometry: skinkit/kit.json. Saving: the export_skin_files command.
//  - "Studio look" bakes what the Remap tab's 3D view shows (its design or colours, labels and
//    placed decals, via Controller3D.look()), so there is one place to make looks.
//  - "Your picture": the trackpads continue the face plate's picture, take a plain colour, or get
//    their own (one per pad, or one for both); the back plate takes the same picture placed for
//    it, its own, or a plain colour. Every picture has its own placement and print-quality meter.
//  - Text is a decal on the 3D controller ("Add" puts one on the face plate); decals are baked
//    with the look, or printed over your picture when asked.
// Owns window.Studio.skinMaker (for tools and other tabs).
(() => {
  const { invoke } = Studio;
  // Placement controls: once for the face plate (ids "sm-...", data-m), once for the piece being edited ("sm-p...", data-pm).
  const placeHtml = (pre, key, x, y, step, extra = "") => `<div id="${pre}place" hidden>
          <div class="sm-row"><span>Wrap</span>
            <div class="seg" id="${pre}mode"><button data-${key}="cover">Cover</button><button data-${key}="fit">Fit</button><button data-${key}="tile">Repeat</button></div></div>
          ${[["Size", "size", 0.25, 4, 0.01], ["Turn", "rot", -180, 180, 1], ["Left / right", "x", -x, x, step], ["Down / up", "y", -y, y, step]].map(([label, id, min, max, by]) =>
            `<div class="sm-slider"><span>${label}</span><input type="range" id="${pre}${id}" min="${min}" max="${max}" step="${by}"><output id="${pre}${id}-o"></output></div>`).join("\n")}
          <div class="sm-row"><span>Background</span><input type="color" id="${pre}bg"></div>
          ${extra}
          <div class="sm-row"><span></span><button class="text" id="${pre}auto"><span class="icon">auto_fix_high</span>Auto place again</button></div>
        </div>`;
  const html = `
  <style>
    #skinmaker-view .sm-grid { display: grid; grid-template-columns: minmax(330px, 400px) 1fr; gap: var(--page-gap); align-items: start; }
    #skinmaker-view .sm-col { display: grid; gap: var(--page-gap); }
    #skinmaker-view .sm-drop { display: grid; place-items: center; gap: var(--sp-2); min-height: 130px; padding: var(--sp-4); text-align: center; cursor: pointer;
      font-size: var(--fs-md); line-height: var(--lh-md);
      border: 2px dashed color-mix(in srgb, var(--md-on-surface) 25%, transparent); border-radius: var(--r-card); color: var(--text-help); }
    #skinmaker-view .sm-drop.small { min-height: 72px; padding: var(--sp-3); }
    #skinmaker-view .sm-drop.over { border-color: var(--md-primary); background: color-mix(in srgb, var(--md-primary) 10%, transparent); }
    #skinmaker-view .sm-drop img { max-width: 100%; max-height: 110px; border-radius: var(--r-chip); }
    #skinmaker-view .sm-drop.small img { max-height: 64px; }
    /* A label with its control on the right: the shared form row. */
    #skinmaker-view .sm-row { display: flex; gap: var(--sp-2) var(--sp-4); align-items: center; justify-content: space-between; flex-wrap: wrap; min-height: var(--ctl-h); }
    #skinmaker-view .sm-row > span:first-child { color: var(--text-label); font: 500 var(--fs-md)/var(--lh-md) var(--md-font); }
    #skinmaker-view .sm-row select { width: min(220px, 100%); }
    #skinmaker-view .sm-slider { display: grid; grid-template-columns: 90px 1fr 56px; gap: var(--sp-3); align-items: center; font: 500 var(--fs-md)/var(--lh-md) var(--md-font); color: var(--text-label); }
    #skinmaker-view .sm-slider output { text-align: right; color: var(--md-on-surface); font-variant-numeric: tabular-nums; }
    #skinmaker-view .sm-q { display: grid; gap: var(--sp-2); padding: var(--sp-3) var(--sp-4); border-radius: var(--r-card); background: var(--tag-bg); font-size: var(--fs-md); }
    #skinmaker-view .sm-q b { font-size: var(--fs-display); }
    #skinmaker-view .ok b, #skinmaker-view .ok .sm-tone { color: var(--md-success, #5ec34a); }
    #skinmaker-view .warn b, #skinmaker-view .warn .sm-tone { color: #e8b33c; }
    #skinmaker-view .err b, #skinmaker-view .err .sm-tone { color: var(--md-error, #ff6b6b); }
    #skinmaker-view .sm-bar { height: 6px; border-radius: 3px; background: color-mix(in srgb, var(--md-on-surface) 12%, transparent); overflow: hidden; }
    #skinmaker-view .sm-bar i { display: block; height: 100%; background: currentColor; }
    #skinmaker-view .sm-pq { display: grid; grid-template-columns: 1fr auto; gap: var(--sp-1) var(--sp-3); font-size: var(--fs-sm); padding: var(--sp-2) var(--sp-3); border-radius: var(--r-card);
      background: var(--tag-bg); }
    #skinmaker-view .sm-pq b { font-size: var(--fs-sm); }
    #skinmaker-view .sm-pq .sm-note { grid-column: 1 / -1; }
    #skinmaker-view .sm-pieces { display: grid; gap: var(--sp-2); }
    #skinmaker-view .sm-pieces:empty { display: none; }
    #skinmaker-view .sm-view { position: relative; height: 520px; border-radius: var(--r-panel); overflow: hidden; background: radial-gradient(ellipse at 50% 35%, #2c3340, #121418); }
    #skinmaker-view .sm-view canvas { width: 100%; height: 100%; display: block; }
    #skinmaker-view .sm-view .sm-flat { position: absolute; inset: 0; display: grid; place-items: center; padding: 64px var(--sp-4) var(--sp-4); background: #e9ebee; }
    #skinmaker-view .sm-view .sm-flat canvas { width: auto; height: auto; max-width: 100%; max-height: 100%; box-shadow: 0 2px 12px #0004; background: #fff; }
    #skinmaker-view .sm-viewbar { position: absolute; top: var(--sp-3); right: var(--sp-3); display: flex; gap: var(--sp-2); flex-wrap: wrap; justify-content: flex-end; z-index: 1; }
    #skinmaker-view .sm-busy { position: absolute; left: var(--sp-3); bottom: var(--sp-3); font-size: var(--fs-sm); color: #fff; opacity: 0.8; }
    #skinmaker-view .sm-req { font-size: var(--fs-sm); line-height: var(--lh-sm); color: var(--text-help); }
    #skinmaker-view .sm-req b { color: var(--md-on-surface); }
    #skinmaker-view .sm-req ul { margin: var(--sp-2) 0 0; padding-left: var(--sp-4); display: grid; gap: var(--sp-1); }
    #skinmaker-view .sm-status { font-size: var(--fs-sm); line-height: var(--lh-sm); }
    #skinmaker-view .sm-status:empty { display: none; }
    #skinmaker-view .sm-status.err { color: var(--md-error, #ff6b6b); }
    #skinmaker-view .sm-sub { display: grid; gap: var(--card-gap); padding-top: var(--sp-3); border-top: 1px solid color-mix(in srgb, var(--md-on-surface) 12%, transparent); }
    #skinmaker-view .sm-textrow { display: grid; grid-template-columns: 1fr auto auto; gap: var(--sp-2); align-items: center; }
    #skinmaker-view .sm-textrow input[type=text] { min-width: 0; }
    #skinmaker-view [hidden] { display: none !important; }
  </style>
  <div class="sm-grid">
    <div class="sm-col">
      <section class="card">
        <p class="sm-note">Design a vinyl skin for the face plate and both trackpads. Buttons aren't covered. <b>Untested:</b> nobody has cut one and put it on a real controller yet.</p>
        <div class="seg" id="sm-src">
          <button data-src="image" class="on">Your picture</button>
          <button data-src="design">Studio look</button>
        </div>
        <label class="switch" id="sm-back-wrap" hidden><input type="checkbox" id="sm-back"><span>Back plate too</span></label>
        <p class="sm-note" id="sm-back-note" hidden>The back plate wraps around the grips. By calculation it needs about 3% stretch there: warm the film gently while you lay it.</p>
      </section>

      <section class="card" id="sm-image-card">
        <div class="sm-drop" id="sm-drop" tabindex="0">
          <span class="icon" style="font-size:40px">add_photo_alternate</span>
          <div><b>Drop a picture or pattern</b><br>or click to choose (PNG, JPG, WebP, SVG)</div>
        </div>
        <input type="file" id="sm-file" accept="image/*" hidden>
        <p class="sm-note" id="sm-info"></p>
        ${placeHtml("sm-", "m", 80, 60, 0.5)}
      </section>

      <section class="card" id="sm-pieces-card">
        <div class="sm-row"><span>Trackpads</span>
          <div class="seg" id="sm-pads"><button data-p="continue">Continue</button><button data-p="own">Own picture</button><button data-p="solid">Plain</button></div></div>
        <div class="sm-row" id="sm-backmode-row" hidden><span>Back plate</span>
          <div class="seg" id="sm-backmode"><button data-b="same">Same picture</button><button data-b="own">Own picture</button><button data-b="solid">Plain</button></div></div>
        <div class="sm-sub" id="sm-pe" hidden>
          <div class="seg" id="sm-pe-tabs"></div>
          <label class="switch" id="sm-link-wrap"><input type="checkbox" id="sm-link" checked><span>One picture for both trackpads</span></label>
          <div class="sm-drop small" id="sm-pdrop" tabindex="0"></div>
          <input type="file" id="sm-pfile" accept="image/*" hidden>
          <p class="sm-note" id="sm-pnote"></p>
          ${placeHtml("sm-p", "pm", 40, 40, 0.25, `<div class="sm-pq" id="sm-pq"></div>`)}
        </div>
      </section>

      <section class="card" id="sm-design-card" hidden>
        <div class="sm-row"><span>Look</span><select id="sm-design"></select></div>
        <p class="sm-note" id="sm-look-note">Make the look in the 3D view's Skin sheet (designs, colours, pictures and text); it's baked here as you change it.</p>
        <div class="sm-slider"><span>Printed glow</span><input type="range" id="sm-glow" min="0" max="1" step="0.05" value="0.5"><output id="sm-glow-o"></output></div>
        <p class="sm-note">Neon, gloss and metal can't be printed. Glow is printed as brighter colour. For real chrome or metal, use a 3M 2080 specialty film instead.</p>
      </section>

      <section class="card" id="sm-text-card">
        <div class="sm-row"><span>Pictures and text</span><span class="sm-note" id="sm-dc-count"></span></div>
        <label class="switch" id="sm-dc-wrap"><input type="checkbox" id="sm-dc"><span>Print them over your picture</span></label>
        <p class="sm-note" id="sm-dc-note"></p>
        <div class="sm-textrow"><input type="text" id="sm-text" placeholder="Text for the face plate" maxlength="40"><input type="color" id="sm-textcol" value="#ffffff"><button id="sm-textadd"><span class="icon">title</span>Add</button></div>
        <div class="sm-row"><span></span><button class="text" id="sm-dc-edit"><span class="icon">open_with</span>Move and turn on the 3D controller</button></div>
      </section>

      <section class="card">
        <div class="sm-q" id="sm-q"><span>Print resolution</span><b id="sm-dpi">–</b><div class="sm-bar"><i id="sm-bar"></i></div><span class="sm-note" id="sm-qnote">Add a picture to see its print quality.</span></div>
        <div class="sm-pieces" id="sm-qpieces"></div>
        <div class="sm-req" id="sm-req"></div>
      </section>

      <section class="card">
        <div class="sm-row"><span>Export at</span><div class="seg" id="sm-xdpi"><button data-d="300" class="on">300 dpi</button><button data-d="600">600 dpi</button></div></div>
        <div class="sm-row" id="sm-clear-row" hidden><span>Opening gap</span><div class="seg" id="sm-clear"></div></div>
        <div class="beta-note" role="note"><span class="nav-badge">Untested</span><span><b>Nobody has cut one of these and put it on a real controller yet.</b> The shapes come from the same Valve CAD model as the 3D view, not from measuring a controller, so the fit is unproven. Print the 1:1 paper test page and check it on your controller before you pay for vinyl.</span></div>
        <button class="primary" id="sm-export" disabled><span class="icon">print</span>Export print files</button>
        <div class="sm-status" id="sm-status"></div>
        <p class="sm-note">You get a print-shop PDF (art at true size + CutContour cut line + spec page), the art as PNG, a self-contained print-and-cut SVG, the cut line as SVG (mm, plus 72 and 96 px/in copies for Silhouette and Cricut) and DXF, and a 1:1 paper test page. The opening gap is the space left between the vinyl and each button, stick and trackpad, worked out from Valve's CAD model. Print on 3M IJ180 with 8518 (gloss) or 8520 (matte) laminate and contour-cut with a blade. Don't laser-cut it: wrap vinyl is PVC.</p>
      </section>
    </div>

    <div class="sm-col">
      <div class="sm-view" id="sm-view">
        <div class="sm-viewbar">
          <div class="seg" id="sm-side" hidden><button data-side="front" class="on">Front</button><button data-side="back">Back</button></div>
          <div class="seg"><button data-v="3d" class="on">On the controller</button><button data-v="flat">Print sheet</button></div>
          <div class="seg" id="sm-finish"><button data-f="gloss" class="on">Gloss</button><button data-f="matte">Matte</button></div>
        </div>
        <div class="sm-flat" id="sm-flat" hidden></div>
        <div class="sm-busy" id="sm-busy"></div>
      </div>
      <p class="sm-note">The preview shows the cut lines on Valve's CAD model: clear of every button by the gap you choose, stopping where the shell curves away. A real controller may differ. Keep faces and text 3 mm away from edges and openings (the dashed line on the print sheet).</p>
    </div>
  </div>`;

  const pane = Studio.addTab({ id: "skinmaker", title: "Skin Maker", html, onShow: () => start() });
  const $ = (id) => pane.querySelector("#" + id);
  /** Light the button of a segmented control: the one whose data-`key` is `v`. */
  const mark = (key, v) => pane.querySelectorAll(`[data-${key}]`).forEach((b) => b.classList.toggle("on", b.dataset[key] === String(v)));
  const PREVIEW_PX = 7; // px per mm for the live preview (~1400 px wide sheet)
  const PADS = ["pad_left", "pad_right"];
  const TAB_LABEL = { pad_left: "Left pad", pad_right: "Right pad", back: "Back plate" };

  let SM = null, rawKit = null, kit = null; // kit = the view being printed (SM.kitView)
  const CURRENT = "@3d"; // the look on the 3D controller (Remap tab)
  let src = "image", design = CURRENT, glow = 0.5, exportDpi = 300, finish = "gloss", lookStale = false;
  let view3d = null, art = null, flatStale = false, started = false, renderToken = 0;
  let clearance = null; // opening gap (mm), one of kit.json's pre-baked clearances
  let padsMode = "continue", padsLinked = true, backOn = false, backMode = "same", editPiece = "pad_left", printDecals = false;
  // A piece's uploaded picture: the decoded image, its analysis (info), where it sits (place) and
  // the placement the sliders are relative to (base). `front` is the face plate.
  const newPiece = () => ({ img: null, info: null, place: null, base: null, name: "", file: "", url: "" });
  const pieces = { front: { ...newPiece(), name: "skin" }, pad_left: newPiece(), pad_right: newPiece(), back: newPiece() };
  const face = pieces.front;
  // Object URLs of the stored pictures: revoked once no preview can show them any more (the decoded Image stays for the bake).
  const liveUrls = new Set();
  function sweepUrls() {
    const used = new Set(Object.values(pieces).map((p) => p.url));
    for (const u of liveUrls) if (!used.has(u)) { URL.revokeObjectURL(u); liveUrls.delete(u); }
  }

  async function start() {
    if (started) {
      if (view3d) await view3d.ensure(); // rebuilt if it was given back while off screen
      view3d?.resize(); syncDecalCard(); if (lookStale) refresh(); return;
    }
    started = true;
    try {
      SM = await import("../skinmaker/bake.js");
      const { DESIGNS } = await import("../view3d/designs.js");
      rawKit = await SM.loadKit();
      viewKit();
      clearance = kit.clearance;
      syncClearance();
      $("sm-back-wrap").hidden = !kit.hasBack;
      $("sm-design").innerHTML = `<option value="${CURRENT}">The look on the 3D controller</option>`
        + DESIGNS.map((d) => `<option value="${d.id}">${d.name}</option>`).join("");
      $("sm-design").value = design;
      requirements();
      syncPieces();
      syncDecalCard();
      view3d = previewHolder();
      view3d.setKit(kit);
      await view3d.ensure();
      refresh();
    } catch (e) {
      $("sm-busy").textContent = `Couldn't start the Skin Maker: ${e.message ?? e}`;
      console.error(e);
    }
  }
  /** The kit as it prints now (back plate, opening gap), for the preview too. */
  function viewKit() {
    kit = SM.kitView(rawKit, { back: backOn, clearance });
    view3d?.setKit(kit);
  }

  // ---------- requirements and quality ----------
  const stats = (n) => kit.pieces.find((p) => p.name === n)?.stats;
  function requirements() {
    const px = (dpi, n) => { const r = SM.requiredPixels(kit, dpi, n); return `${r.w} × ${r.h} px`; };
    const f = stats("front").size_mm, pad = stats("pad_left")?.size_mm, back = stats("back")?.size_mm;
    $("sm-req").innerHTML = `<b>What to upload</b><ul>
      <li><b>Pictures:</b> at least <b>${px(300)}</b> (300 dpi over the ${f[0].toFixed(0)} × ${f[1].toFixed(0)} mm face plate plus 2 mm bleed). <b>${px(600)}</b> or more is best. Under ${px(150)} will look soft.</li>
      ${pad ? `<li><b>Trackpad pictures:</b> at least <b>${px(300, "pad_left")}</b> each (${pad[0].toFixed(1)} mm square pads plus bleed).</li>` : ""}
      ${back ? `<li><b>Back plate picture:</b> at least <b>${px(300, "back")}</b> (${back[0].toFixed(0)} × ${back[1].toFixed(0)} mm plus bleed).</li>` : ""}
      <li><b>Patterns:</b> any seamless tile. Each tile needs 12 px per mm of its printed size (a 40 mm tile needs 475 px or more).</li>
      <li>PNG, JPG, WebP or SVG in sRGB colour. Landscape pictures fit best (the face plate is about 3:2).</li>
      <li>Keep faces, logos and text 3 mm away from edges and openings.</li></ul>`;
  }
  /** Pieces that print their own picture now (names). */
  const ownPieces = () => [...(padsMode === "own" ? PADS : []), ...(kit?.back && backMode !== "solid" ? ["back"] : [])];
  /** What a picture printing under 300 dpi would need. */
  const need300 = (p, dpi) => (dpi < 300 ? ` For 300 dpi at this size you need ${Math.ceil(p.info.width * 300 / dpi)} × ${Math.ceil(p.info.height * 300 / dpi)} px.` : "");
  function qualityLine(n) {
    const p = pieces[n], label = SM.PIECE_LABELS[n];
    if (!p.place) return `<div class="sm-pq"><span>${label}</span><span class="sm-note">${n === "back" && backMode === "same" ? "Add your picture first" : "No picture yet: plain colour"}</span></div>`;
    const dpi = SM.dpiOf(p.place), q = SM.quality(dpi);
    return `<div class="sm-pq ${q.tone}"><span>${label}</span><span class="sm-tone">${Math.round(dpi)} dpi, ${q.label}</span></div>`;
  }
  function showQuality() {
    // designs are drawn at whatever resolution you export
    const dpi = src === "design" ? exportDpi : face.place ? SM.dpiOf(face.place) : null;
    const q = dpi == null ? null : SM.quality(dpi);
    $("sm-q").className = `sm-q ${q?.tone ?? ""}`;
    $("sm-dpi").textContent = q ? `${Math.round(dpi)} dpi · ${q.label}` : "–";
    $("sm-bar").style.width = q ? `${Math.min(100, dpi / 6)}%` : "0";
    $("sm-qnote").textContent = src === "design" ? "Designs are drawn fresh at the export resolution, so they're always sharp."
      : q ? `Face plate: ${q.note}${need300(face, dpi)}` : "Add a picture to see its print quality.";
    $("sm-qpieces").innerHTML = src === "image" && face.img ? ownPieces().map(qualityLine).join("") : "";
    $("sm-export").disabled = !(src === "design" || face.img);
  }
  function pieceQuality() {
    const p = pieces[editPiece];
    if (!p.place) return;
    const dpi = SM.dpiOf(p.place), q = SM.quality(dpi);
    $("sm-pq").className = "sm-pq " + q.tone;
    $("sm-pq").innerHTML = `<span>Print resolution</span><b>${Math.round(dpi)} dpi, ${q.label}</b><span class="sm-note">${q.note}${need300(p, dpi)}</span>`;
  }

  // ---------- placement: the face plate's controls ("sm-") and the edited piece's ("sm-p") ----------
  const boxOf = (n) => SM.pieceBox(kit, n);
  const target = (pre) => (pre === "sm-" ? "front" : editPiece);
  function syncPlace(pre) {
    const n = target(pre), { place, base } = pieces[n];
    $(pre + "place").hidden = !place;
    if (!place) return;
    const b = boxOf(n);
    mark(n === "front" ? "m" : "pm", place.mode);
    $(pre + "size").value = place.scale / base.scale;
    $(pre + "rot").value = place.rotate;
    if (n !== "front") { // the move sliders reach half the piece's long side
      const lim = Math.ceil(Math.max(b.w, b.h) / 2);
      for (const axis of "xy") { $(pre + axis).min = -lim; $(pre + axis).max = lim; }
    }
    $(pre + "x").value = place.cx - b.cx;
    $(pre + "y").value = place.cy - b.cy;
    $(pre + "bg").value = place.background;
    outputs(pre);
  }
  const glowOutput = () => { $("sm-glow-o").textContent = `${Math.round(glow * 100)}%`; };
  function outputs(pre) {
    const { place, info } = pieces[target(pre)], value = (id) => +$(pre + id).value;
    $(pre + "size-o").textContent = place.mode === "tile" ? `${(place.scale * info.width).toFixed(0)} mm` : `${Math.round(value("size") * 100)}%`;
    $(pre + "rot-o").textContent = `${Math.round(place.rotate)}°`;
    $(pre + "x-o").textContent = `${value("x").toFixed(1)} mm`;
    $(pre + "y-o").textContent = `${value("y").toFixed(1)} mm`;
    if (pre === "sm-") glowOutput();
  }
  /** A placement in `mode` for picture `inf` on piece `n` (the auto placement, then the mode's rule). */
  function placeFor(mode, inf, n) {
    const b = boxOf(n), p = SM.autoPlace(kit, inf, n);
    if (mode === "tile" && p.mode !== "tile") return { ...p, mode: "tile", scale: Math.min(60, Math.max(12, inf.width / 300 * 25.4), Math.max(b.w, b.h)) / inf.width };
    if (mode === "fit") return { ...p, mode: "fit", rotate: 0, cx: b.cx, cy: b.cy, scale: Math.min(b.w / inf.width, b.h / inf.height) };
    if (mode === "cover" && p.mode !== "cover") return { ...p, mode: "cover", rotate: 0, cx: b.cx, cy: b.cy, scale: Math.max(b.w / inf.width, b.h / inf.height) };
    return p;
  }
  /** Piece `n` gets placement `pl` (the sliders start over from it), and picture `pic` when given. */
  function setPlace(n, pl, pic) { Object.assign(pieces[n], pic, { place: pl, base: { ...pl } }); }
  /** Piece `n` takes a picture ({ img, info, url, name, file }) with its own auto placement. */
  const setPicture = (n, pic) => setPlace(n, SM.autoPlace(kit, pic.info, n), pic);

  // ---------- pictures ----------
  /** Decode and analyse a picture file; null, with a message in `note`, when it isn't one. */
  async function readImage(file, note) {
    const url = URL.createObjectURL(file), img = new Image();
    img.decoding = "async";
    img.src = url;
    try {
      await img.decode();
      if (!img.naturalWidth) { img.width = 4000; img.height = 2800; } // SVGs without a size: rasterise big enough for 600 dpi
      return { img, url, info: SM.analyse(img), name: file.name.replace(/\.[^.]+$/, "").slice(0, 40) || "skin", file: file.name };
    } catch {
      URL.revokeObjectURL(url);
      $(note).textContent = "Couldn't read that file as a picture.";
      return null;
    }
  }
  const escapeHtml = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
  async function useImage(file) {
    const r = await readImage(file, "sm-info");
    if (!r) return;
    liveUrls.add(r.url);
    setPicture("front", r);
    const { info, place } = face;
    $("sm-drop").innerHTML = `<img src="${r.url}" alt=""><div>${escapeHtml(r.file)} · ${info.width} × ${info.height} px</div>`;
    $("sm-info").textContent = info.tileable
      ? `Seamless pattern: repeated across the skin${Math.abs(place.rotate) > 1 ? `, turned ${Math.round(place.rotate)}° so its lines run along the controller` : ""}.`
      : `Picture: covers the whole face plate, cropped around the detail.`;
    if (backMode === "same") sameBack(true);
    syncPlace("sm-");
    syncPieces();
    refresh();
    sweepUrls();
  }
  /** Back plate "Same picture": the face plate's picture, placed on its own for the back plate. */
  function sameBack(reset = false) {
    if (!face.img) Object.assign(pieces.back, newPiece());
    else if (reset || pieces.back.img !== face.img) setPicture("back", { ...face, url: "", file: "" });
  }
  async function usePieceImage(file, n) {
    const r = await readImage(file, "sm-pnote");
    if (!r) return;
    liveUrls.add(r.url);
    for (const t of PADS.includes(n) && padsLinked ? PADS : [n]) setPicture(t, r);
    if (n === "back") backMode = "own";
    syncPieces();
    refresh();
    sweepUrls();
  }
  /** Which pieces the editor offers, and the editor for the active one. */
  function syncPieces() {
    if (!kit) return;
    mark("p", padsMode);
    mark("b", backMode);
    $("sm-backmode-row").hidden = !kit.back;
    $("sm-pieces-card").hidden = src !== "image";
    const own = ownPieces();
    $("sm-pe").hidden = !own.length;
    if (own.length) {
      if (!own.includes(editPiece)) editPiece = own[0];
      $("sm-pe-tabs").innerHTML = own.map((n) => `<button data-pe="${n}" class="${n === editPiece ? "on" : ""}">${TAB_LABEL[n]}</button>`).join("");
      const p = pieces[editPiece], both = PADS.includes(editPiece) && padsLinked, same = editPiece === "back" && backMode === "same";
      $("sm-link-wrap").hidden = !PADS.includes(editPiece);
      $("sm-link").checked = padsLinked;
      $("sm-pdrop").hidden = same;
      $("sm-pdrop").innerHTML = p.img && !same
        ? `<img src="${p.url}" alt=""><div>${escapeHtml(p.file || p.name)} · ${p.info.width} × ${p.info.height} px${both ? " (both pads)" : ""}</div>`
        : `<span class="icon">add_photo_alternate</span><div><b>Drop a picture for ${both ? "both trackpads" : SM.PIECE_LABELS[editPiece].toLowerCase()}</b><br>or click to choose</div>`;
      $("sm-pnote").textContent = same ? (face.img ? "Your face plate picture, placed for the back plate on its own: move it here." : "Add your picture first.")
        : both && p.img ? "Each pad keeps its own placement: pick a pad above to fine-tune it." : "";
      syncPlace("sm-p");
      pieceQuality();
    }
    showQuality();
  }
  /** compose()'s per-piece art for the current settings. */
  function artMap() {
    const own = (n) => ({ kind: "own", img: pieces[n].img, place: pieces[n].place });
    const a = {};
    for (const n of PADS) a[n] = padsMode === "own" ? own(n) : { kind: padsMode };
    if (kit.back) {
      if (backMode === "same") sameBack();
      a.back = backMode === "solid" ? { kind: "solid" } : own("back");
    }
    return a;
  }
  function syncClearance() {
    $("sm-clear-row").hidden = !(kit.clearances?.length > 1);
    $("sm-clear").innerHTML = (kit.clearances ?? []).map((c) => `<button data-c="${c}" class="${c === clearance ? "on" : ""}">${c} mm</button>`).join("");
  }
  /**
   * Opening gap: swap in that pre-baked cut. Only the openings move (same outer edge, bleed and
   * surface), so the art is the same: it is shown again as it is, not composed or baked again.
   */
  function setClearance(c) {
    clearance = c;
    viewKit();
    syncClearance();
    view3d?.setArt(art);
    drawFlat();
  }
  function setBack(on) {
    backOn = on;
    art = null; // the sheet changes size: nothing to show until the next render
    viewKit();
    $("sm-back").checked = backOn;
    $("sm-back-note").hidden = !backOn;
    $("sm-side").hidden = !backOn;
    if (backOn && backMode === "same") sameBack(true);
    requirements();
    syncPieces();
    if (!backOn) view3d?.side("front");
    refresh();
  }

  // ---------- pictures and text (decals on the 3D controller) ----------
  const engine = () => window.Controller3D?.decals?.() ?? null;
  const placedDecals = () => engine()?.list().filter((d) => d.position && d.visible !== false) ?? [];
  function syncDecalCard() {
    const n = placedDecals().length;
    $("sm-dc-count").textContent = engine() ? (n ? `${n} on the 3D controller` : "none yet") : "";
    const imageMode = src === "image";
    $("sm-dc-wrap").hidden = !imageMode;
    $("sm-dc").checked = printDecals;
    $("sm-dc-note").textContent = imageMode
      ? "Pictures and text you put on the 3D controller (Skin sheet, Pictures and text) can be printed over your picture. Only what lies on the face plate, trackpads and back plate is printed."
      : design === CURRENT ? "Included: the look on the 3D controller is baked with them, where they sit." : "Pick \"The look on the 3D controller\" to print them.";
    $("sm-dc-edit").disabled = !engine();
    $("sm-textadd").disabled = !engine();
  }
  let lastText = null;
  async function addText() {
    const E = engine(), text = $("sm-text").value.trim();
    if (!E || !text) return;
    try {
      // The face plate's biggest free strip is along the top, between the shoulder buttons (about
      // 40 x 10 mm of clear vinyl, measured on kit.json); only on the shell, never over buttons.
      lastText = await E.addOnPart("Body", { text, color: $("sm-textcol").value, outline: "rgba(0,0,0,0.35)" }, { scale: 0.24, offsetY: 0.29 });
      $("sm-text").value = "";
      if (src === "image") printDecals = true;
      syncDecalCard();
      refresh();
    } catch (e) { $("sm-dc-note").textContent = `Couldn't add the text: ${e.message ?? e}`; }
  }
  function editOn3d() {
    if (!engine()) return;
    Studio.show?.("remap-view");
    window.Controller3D.openSkinSheet?.(lastText ?? placedDecals().at(-1)?.id ?? null);
  }

  // ---------- rendering ----------
  /** What to bake: the 3D view's look (spec + labels + its decal engine), or a design by id. */
  function lookArgs() {
    const cur = window.Controller3D?.look?.(), steamLogo = cur?.steamLogo ?? true;
    if (design === CURRENT && cur?.spec) return { look: cur.spec, labels: cur.labels, steamLogo, decals: cur.decals };
    return { look: design === CURRENT ? "stock" : design, labels: null, steamLogo, decals: null };
  }
  function bake(pxPerMm) {
    const { look, ...opts } = lookArgs();
    return SM.bakeLook(kit, look, pxPerMm, { glow, ...opts });
  }
  /** Uploaded picture(s), plus the 3D view's pictures and text printed over them when asked. */
  async function composeAll(pxPerMm) {
    const cv = SM.compose(kit, face.img, face.place, pxPerMm, artMap());
    if (printDecals && placedDecals().length) {
      const over = await SM.bakeLook(kit, null, pxPerMm, { glow, decals: engine(), decalsOnly: true });
      cv.getContext("2d").drawImage(over, 0, 0);
    }
    return cv;
  }
  // Re-bake when the 3D view's look or decals change (later, if this tab isn't showing).
  window.addEventListener("studio:look", () => {
    if (!started) return;
    syncDecalCard();
    if (!(src === "design" ? design === CURRENT : printDecals && face.img)) return;
    if (pane.offsetParent !== null) refresh(400); else lookStale = true;
  });
  let refreshTimer = 0;
  function refresh(delay = 0) {
    clearTimeout(refreshTimer);
    refreshTimer = setTimeout(render, delay);
  }
  async function render() {
    if (!kit || !view3d) return;
    showQuality();
    const token = ++renderToken;
    $("sm-busy").textContent = src === "design" ? "Baking the design…" : "";
    try {
      lookStale = false;
      const cv = src === "design" ? await bake(PREVIEW_PX) : face.img ? await composeAll(PREVIEW_PX) : null;
      if (token !== renderToken) return;
      art = cv;
      view3d.setArt(cv);
      drawFlat();
      $("sm-busy").textContent = "";
    } catch (e) {
      $("sm-busy").textContent = `Preview failed: ${e.message ?? e}`;
      console.error(e);
    }
  }

  // Print sheet: art + cut lines + 3 mm safe zone, as the printer will see it. Drawn only while it
  // shows; a change while the 3D preview is up marks it stale for the next switch.
  function drawFlat() {
    flatStale = $("sm-flat").hidden;
    if (flatStale) return;
    const { cv, g, base } = SM.kitCanvas(kit, PREVIEW_PX);
    g.fillStyle = "#fff"; g.fillRect(0, 0, cv.width, cv.height);
    if (art) g.drawImage(art, 0, 0);
    g.setTransform(base);
    const strokeRings = (rings) => { for (const r of rings) { SM.pathOf(g, [r]); g.stroke(); } };
    for (const p of kit.pieces) {
      g.lineWidth = 0.25; g.strokeStyle = "#ec008c";
      strokeRings(p.cut);
      // 3 mm safe line: a translucent band inside the cut
      g.save();
      SM.pathOf(g, p.cut); g.clip("evenodd");
      g.lineWidth = 6; g.strokeStyle = "rgba(255,255,255,0.18)";
      strokeRings(p.cut);
      g.restore();
    }
    $("sm-flat").replaceChildren(cv);
  }

  // ---------- 3D preview ----------
  async function createPreview({ onHidden }) {
    const THREE = await import("three");
    const { OrbitControls } = await import("three/addons/controls/OrbitControls.js");
    const { RoomEnvironment } = await import("three/addons/environments/RoomEnvironment.js");
    const host = $("sm-view");
    const renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true });
    renderer.setPixelRatio(Math.min(devicePixelRatio, 2));
    renderer.outputColorSpace = THREE.SRGBColorSpace;
    renderer.toneMapping = THREE.NeutralToneMapping;
    host.prepend(renderer.domElement);
    const scene = new THREE.Scene();
    const pmrem = new THREE.PMREMGenerator(renderer), room = new RoomEnvironment();
    const env = pmrem.fromScene(room, 0.04);
    pmrem.dispose(); room.dispose();
    scene.environment = env.texture;
    scene.environmentIntensity = 0.7;
    const camera = new THREE.PerspectiveCamera(30, 1, 0.01, 5);
    camera.position.set(0, 0.02, 0.27);
    const key = new THREE.DirectionalLight(0xffffff, 1.8); key.position.set(0.3, 0.5, 0.6);
    camera.add(key); scene.add(camera); // the key light rides with the camera, so the back is lit too
    scene.add(new THREE.HemisphereLight(0xffffff, 0x202020, 0.5));
    const controls = new OrbitControls(camera, renderer.domElement);
    controls.enableDamping = true; controls.enablePan = false; controls.minDistance = 0.14; controls.maxDistance = 0.6;

    // The controller as it comes: dark plastic everywhere (a fresh copy of the model, so the
    // Remap view's skin and highlights are untouched).
    const model = (await SM.modelLoader().loadAsync(SM.MODEL_URL)).scene;
    const plastic = new THREE.MeshPhysicalMaterial({ color: 0x2b2b30, roughness: 0.55, clearcoat: 0.2 });
    const socket = new THREE.MeshStandardMaterial({ color: 0x0b0b0d, roughness: 0.95, side: THREE.DoubleSide });
    model.traverse((o) => { if (o.isMesh) o.material = /skirt$/i.test(o.name) ? socket : plastic; });
    scene.add(model);

    // The skin: each kit piece's own surface mesh, textured from the flat sheet and cut by the mask.
    const tex = new THREE.CanvasTexture(document.createElement("canvas"));
    tex.colorSpace = THREE.SRGBColorSpace; tex.anisotropy = 8;
    const mask = new THREE.CanvasTexture(document.createElement("canvas"));
    const skinMat = new THREE.MeshPhysicalMaterial({ map: tex, alphaMap: mask, alphaTest: 0.5, roughness: 0.25, clearcoat: 1, clearcoatRoughness: 0.08,
      polygonOffset: true, polygonOffsetFactor: -2, polygonOffsetUnits: -4, side: THREE.DoubleSide });
    const skin = new THREE.Group();
    skin.visible = false;
    scene.add(skin);
    let dirty = true;
    /** New picture for a texture. GPU storage is fixed-size, so a new size needs a fresh texture. */
    function setImage(t, cv) {
      const old = t.image;
      if (old && (old.width !== cv.width || old.height !== cv.height)) t.dispose();
      t.image = cv;
      t.needsUpdate = true;
    }
    /** (Re)build the skin meshes for a kit view: the sheet grows when the back plate is on. */
    function setKit(k) {
      for (const m of [...skin.children]) { m.geometry.dispose(); skin.remove(m); }
      const [W, H] = k.size_mm;
      for (const p of k.pieces) {
        const g = new THREE.BufferGeometry();
        g.setAttribute("position", new THREE.Float32BufferAttribute(p.pos, 3));
        const uv = new Float32Array(p.uv.length);
        for (let i = 0; i < uv.length; i += 2) { uv[i] = p.uv[i] / W; uv[i + 1] = p.uv[i + 1] / H; }
        g.setAttribute("uv", new THREE.BufferAttribute(uv, 2));
        g.setIndex(p.faces);
        g.computeVertexNormals();
        skin.add(new THREE.Mesh(g, skinMat));
      }
      setImage(mask, SM.cutMask(k, PREVIEW_PX));
      skin.visible = false; // until art for this layout arrives
      dirty = true;
    }
    controls.addEventListener("change", () => (dirty = true));
    let looping = false, fly = null, gone = false;
    function resize() {
      const r = host.getBoundingClientRect();
      if (!r.width) return;
      renderer.setSize(r.width, r.height, false);
      camera.aspect = r.width / r.height; camera.updateProjectionMatrix(); dirty = true;
      wake(); // the pane was shown (or resized): make sure the loop is running
    }
    const sizes = new ResizeObserver(resize);
    sizes.observe(host);
    resize();
    // The loop stops itself while the pane is hidden (no per-frame work on other pages); resize() restarts it,
    // and the ResizeObserver fires when the pane is shown again.
    function wake() { if (!looping && !gone) { looping = true; requestAnimationFrame(loop); } }
    function loop() {
      if (gone) { looping = false; return; }
      if (host.offsetParent === null) { looping = false; onHidden(); return; }
      if (fly) { camera.position.lerp(fly, 0.18); if (camera.position.distanceTo(fly) < 0.001) fly = null; dirty = true; }
      if (controls.update()) dirty = true;
      if (dirty) { renderer.render(scene, camera); dirty = false; }
      requestAnimationFrame(loop);
    }
    wake();
    return {
      resize,
      setKit,
      setArt(cv) {
        skin.visible = !!cv;
        if (cv) setImage(tex, cv);
        dirty = true;
      },
      setFinish(f) {
        Object.assign(skinMat, f === "matte" ? { roughness: 0.62, clearcoat: 0 } : { roughness: 0.25, clearcoat: 1, clearcoatRoughness: 0.08 });
        skinMat.needsUpdate = true; dirty = true;
      },
      /** Turn to the front or the back. */
      side(s) {
        const d = camera.position.distanceTo(controls.target);
        fly = new THREE.Vector3(0, 0.07, s === "back" ? -1 : 1).normalize().multiplyScalar(d);
      },
      /** Where the camera is (and is flying to), to carry over a rebuild. */
      get view() { return { pos: camera.position.clone(), target: controls.target.clone(), fly: fly?.clone() ?? null }; },
      set view(v) { camera.position.copy(v.pos); controls.target.copy(v.target); fly = v.fly; controls.update(); dirty = true; },
      /** Give everything back: GL context, the model copy, the environment, the skin's textures. */
      dispose() {
        gone = true;
        sizes.disconnect();
        controls.dispose();
        model.traverse((o) => o.geometry?.dispose());
        for (const m of [...skin.children]) m.geometry.dispose();
        for (const x of [plastic, socket, skinMat, tex, mask, env]) x.dispose();
        renderer.dispose();
        renderer.forceContextLoss(); // dispose() alone leaves the GL context alive until the page dies
        renderer.domElement.remove();
      },
    };
  }

  // The preview is built when the page is first shown and given back after 60 s off screen (or with
  // the window hidden), as the Remap view's 3D does (Controller3D.gpu); start() rebuilds it on return
  // with the same kit, art, finish and camera. Calls in between are kept for the rebuild.
  const PREVIEW_RELEASE_MS = 60000;
  function previewHolder() {
    let live = null, building = null, timer = 0, kitNow = null, artNow = null, cam = null, sideNow = null;
    const offScreen = () => pane.offsetParent === null || document.hidden;
    const cancel = () => { clearTimeout(timer); timer = 0; };
    const schedule = () => { if (live && !timer) timer = setTimeout(release, PREVIEW_RELEASE_MS); };
    function release() {
      cancel();
      if (!live || !offScreen()) return false;
      cam = live.view;
      live.dispose();
      live = null;
      return true;
    }
    document.addEventListener("visibilitychange", () => { if (document.hidden) schedule(); else if (!offScreen()) cancel(); });
    return {
      ensure() {
        if (live) { if (offScreen()) schedule(); else cancel(); return Promise.resolve(live); }
        building ??= createPreview({ onHidden: schedule }).then((p) => {
          building = null;
          live = p;
          if (kitNow) p.setKit(kitNow);
          if (finish !== "gloss") p.setFinish(finish);
          if (artNow) p.setArt(artNow);
          if (cam) p.view = cam;
          if (sideNow) { p.side(sideNow); sideNow = null; }
          if (offScreen()) schedule();
          return p;
        }, (e) => { building = null; throw e; });
        return building;
      },
      resize() { live?.resize(); },
      setKit(k) { kitNow = k; artNow = null; live?.setKit(k); },
      setArt(cv) { artNow = cv; live?.setArt(cv); },
      setFinish(f) { live?.setFinish(f); },
      side(s) {
        mark("side", s);
        if (live) live.side(s); else sideNow = s;
      },
      get released() { return !live && !building; },
      release,
    };
  }

  // ---------- export ----------
  async function exportFiles() {
    const st = $("sm-status");
    st.className = "sm-status";
    st.textContent = `Rendering at ${exportDpi} dpi…`;
    $("sm-export").disabled = true;
    try {
      const pxmm = exportDpi / 25.4;
      const cv = src === "design" ? await bake(pxmm) : await composeAll(pxmm);
      const png = await SM.pngWithDpi(cv, exportDpi);
      const pngB64 = SM.toBase64(png);
      const look = src === "design" ? lookArgs() : null;
      const base = (look ? (design === CURRENT ? `look-${look.look?.id ?? "custom"}` : design) : face.name).replace(/[^\w.-]+/g, "_");
      const pieceArt = look ? null : Object.fromEntries(Object.entries(artMap()).map(([n, a]) => [n, a.kind === "own" && a.place
        ? { kind: n === "back" && backMode === "same" ? "same picture" : "own picture", file: pieces[n].file || pieces[n].name, dpi: Math.round(SM.dpiOf(a.place)), ...a.place }
        : { kind: a.kind === "continue" ? "continues the face plate" : "plain colour" }]));
      const info = {
        made_with: "Steam Controller Studio Skin Maker (unofficial; not affiliated with Valve)",
        fit_tested: false, fit_note: "Not tested on a physical controller. Geometry is from Valve's CAD model. Try the paper test print first.",
        kit_size_mm: kit.size_mm, dpi: exportDpi, back_plate: !!kit.back, opening_clearance_mm: kit.clearance,
        source: look
          ? { design: typeof look.look === "string" ? look.look : look.look?.id ?? "custom", labels: look.labels, decals: look.decals?.list().filter((d) => d.position).length ?? 0, glow }
          : { file: face.name, ...face.place, pieces: pieceArt, decals_printed: printDecals ? placedDecals().length : 0 },
        pieces: kit.pieces.map((p) => ({ name: p.name, ...p.stats })),
        print: "3M IJ180mC / IJ180Cv3 + 8518 gloss or 8520 matte laminate, contour cut (blade, not laser)",
        licence: "Outline from Valve's Steam Controller CAD, CC BY-NC-SA 4.0: non-commercial.",
      };
      const mm = (size) => size.map((v) => v.toFixed(1)).join(" x ");
      const front = stats("front"), backP = stats("back");
      const pdf = await SM.printPdf(kit, cv, exportDpi, [
        ["Sheet size", `${mm(kit.size_mm)} mm (page 1 is 1:1, do not scale)`],
        ["Pieces", `face plate ${front ? mm(front.size_mm) : "?"} mm with ${front?.openings ?? "?"} openings; trackpads ${PADS.map(stats).filter(Boolean).map((s) => mm(s.size_mm)).join(", ")} mm`],
        ...(backP ? [["Back plate", `${mm(backP.size_mm)} mm with ${backP.openings} openings (top of the sheet); needs about ${Math.ceil(backP.stretch_needed_p95_pct)}% stretch around the grips, so post-heat it`]] : []),
        ["Art", `${exportDpi} dpi, sRGB, 2 mm bleed past every cut line`],
        ["Cut line", "vector paths in spot colour \"CutContour\" (overprint); contour cut only, no kiss-cut border"],
        ...(kit.clearance != null ? [["Openings", `${kit.clearance} mm clear of every button, stick and trackpad edge (from Valve's CAD model, not measured on a controller)`]] : []),
        ["Fit", "NOT TESTED on a physical controller. Check the paper test page before cutting vinyl"],
        ["Film", "3M IJ180mC or IJ180Cv3 (cast wrap film, air-release adhesive)"],
        ["Laminate", "3M 8518 gloss or 8520 matte"],
        ["Cutting", "blade (plotter / print-and-cut). Do NOT laser-cut: wrap films are PVC."],
        ["Quantity", "1 kit per sheet as laid out; several kits can be nested on a roll"],
        ["Licence", "Outline from Valve's Steam Controller CAD (CC BY-NC-SA 4.0): personal, non-commercial use"],
      ]);
      const files = [
        { name: `${base}_print_and_cut.pdf`, base64: SM.toBase64(pdf), bytes: pdf, type: "application/pdf" },
        { name: `${base}_print.png`, base64: pngB64, bytes: png, type: "image/png" },
        // self-contained: the art is embedded as a data: URI (no PNG to keep next to it)
        { name: `${base}_print_and_cut.svg`, text: SM.cutSvg(kit, `data:image/png;base64,${pngB64}`) },
        { name: `${base}_cut_mm.svg`, text: SM.cutSvg(kit) },
        { name: `${base}_cut_72dpi.svg`, text: SM.cutSvg(kit, null, { units: "72dpi" }) },
        { name: `${base}_cut_96dpi.svg`, text: SM.cutSvg(kit, null, { units: "96dpi" }) },
        { name: `${base}_cut.dxf`, text: SM.cutDxf(kit) },
        { name: `${base}_test_print.svg`, text: SM.testPrintSvg(kit) },
        { name: `${base}_info.json`, text: JSON.stringify(info, null, 2) },
      ];
      if (window.__TAURI__) {
        const dir = await invoke("export_skin_files", { folder: base, files: files.map(({ name, text, base64 }) => ({ name, text, base64 })) });
        st.textContent = `Saved to ${dir}. Try the paper test print on your controller before cutting vinyl.`;
      } else {
        for (const f of files) {
          const blob = f.text != null ? new Blob([f.text]) : new Blob([f.bytes], { type: f.type });
          const a = Object.assign(document.createElement("a"), { href: URL.createObjectURL(blob), download: f.name });
          a.click();
          setTimeout(() => URL.revokeObjectURL(a.href), 60000);
        }
        st.textContent = "Downloaded.";
      }
    } catch (e) {
      st.className = "sm-status err";
      st.textContent = `Export failed: ${e.message ?? e}`;
      console.error(e);
    } finally {
      $("sm-export").disabled = false;
    }
  }

  // ---------- events ----------
  pane.addEventListener("click", (e) => {
    const t = e.target, hit = (sel) => t.closest(sel), data = (key) => t.closest(`[data-${key}]`)?.dataset[key];
    let v;
    if ((v = data("src"))) {
      src = v;
      mark("src", v);
      $("sm-image-card").hidden = src !== "image";
      $("sm-design-card").hidden = src !== "design";
      syncPieces();
      syncDecalCard();
      return refresh();
    }
    if (hit("#sm-drop")) return $("sm-file").click();
    if (hit("#sm-pdrop")) return $("sm-pfile").click();
    // a wrap mode or "Auto place again", for the face plate or the piece being edited
    const again = hit("[data-m], [data-pm], #sm-auto, #sm-pauto");
    if (again) {
      const n = again.closest("#sm-place") ? "front" : editPiece, { info } = pieces[n], mode = again.dataset.m ?? again.dataset.pm;
      if (!info) return;
      setPlace(n, mode ? placeFor(mode, info, n) : SM.autoPlace(kit, info, n));
      if (n === "front") syncPlace("sm-"); else syncPieces();
      return refresh();
    }
    if ((v = data("p"))) { padsMode = v; if (v === "own") editPiece = "pad_left"; syncPieces(); return refresh(); }
    if ((v = data("b"))) {
      backMode = v;
      if (v === "same") sameBack(true);
      else if (v === "own" && pieces.back.img === face.img) Object.assign(pieces.back, newPiece()); // drop the face plate's
      editPiece = "back";
      syncPieces();
      return refresh();
    }
    if ((v = data("pe"))) { editPiece = v; return syncPieces(); }
    if (hit("#sm-textadd")) return addText();
    if (hit("#sm-dc-edit")) return editOn3d();
    if ((v = data("side"))) return view3d?.side(v);
    if ((v = data("v"))) { mark("v", v); $("sm-flat").hidden = v !== "flat"; if (flatStale) drawFlat(); return; }
    if ((v = data("f"))) { finish = v; mark("f", v); return view3d?.setFinish(v); }
    if ((v = data("d"))) { exportDpi = +v; mark("d", v); return showQuality(); }
    if ((v = data("c"))) return setClearance(+v);
    if (hit("#sm-export")) return exportFiles();
  });
  pane.addEventListener("input", (e) => {
    const t = e.target;
    if (t.id === "sm-glow") { glow = +t.value; glowOutput(); return refresh(250); }
    // a placement slider or background colour: sm-size (face plate) … sm-pbg (the piece being edited)
    const [, pre, what] = /^(sm-p?)(size|rot|x|y|bg)$/.exec(t.id) ?? [];
    if (!pre) return;
    const n = target(pre), { place, base } = pieces[n];
    if (!place) return;
    const b = boxOf(n);
    if (what === "size") place.scale = base.scale * +t.value;
    else if (what === "rot") place.rotate = +t.value;
    else if (what === "x") place.cx = b.cx + +t.value;
    else if (what === "y") place.cy = b.cy + +t.value;
    else place.background = t.value;
    outputs(pre);
    if (n !== "front") pieceQuality();
    showQuality();
    refresh(30);
  });
  pane.addEventListener("change", (e) => {
    const t = e.target;
    if (t.id === "sm-design") { design = t.value; syncDecalCard(); refresh(); }
    if (t.id === "sm-file" && t.files?.[0]) useImage(t.files[0]);
    if (t.id === "sm-pfile" && t.files?.[0]) { usePieceImage(t.files[0], editPiece); t.value = ""; }
    if (t.id === "sm-back") setBack(t.checked);
    if (t.id === "sm-link") {
      padsLinked = t.checked;
      // linking copies the shown pad's picture to the other pad (each keeps its own placement)
      if (padsLinked && PADS.includes(editPiece) && pieces[editPiece].img) { setPicture(PADS.find((n) => n !== editPiece), pieces[editPiece]); refresh(); }
      syncPieces();
    }
    if (t.id === "sm-dc") { printDecals = t.checked; refresh(); }
  });
  $("sm-text").addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); addText(); } });
  function dropZone(el, onFile) {
    el.addEventListener("keydown", (e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); el.click(); } });
    el.addEventListener("dragover", (e) => { e.preventDefault(); el.classList.add("over"); });
    el.addEventListener("dragleave", () => el.classList.remove("over"));
    el.addEventListener("drop", (e) => {
      e.preventDefault(); el.classList.remove("over");
      const f = [...(e.dataTransfer?.files ?? [])].find((x) => x.type.startsWith("image/"));
      if (f) onFile(f);
    });
  }
  dropZone($("sm-drop"), useImage);
  dropZone($("sm-pdrop"), (f) => usePieceImage(f, editPiece));

  // For tests and other tabs: Studio.skinMaker.load(file) / .design(id | "@3d") / .back() / .pads() / ...
  window.Studio.skinMaker = {
    async load(file) { await start(); await useImage(file); },
    /** Bake a design by id, or "@3d" for the look on the 3D controller. */
    async design(id = CURRENT) { await start(); pane.querySelector('[data-src="design"]').click(); design = id; $("sm-design").value = id; syncDecalCard(); await render(); },
    /** Back plate on or off. */
    async back(on = true) { await start(); setBack(on); await render(); },
    /** Trackpads: "continue" | "solid" | "own", with pictures { both } or { pad_left, pad_right } (Files). */
    async pads(mode, { both, pad_left, pad_right } = {}) {
      await start();
      padsMode = mode;
      if (both) { padsLinked = true; await usePieceImage(both, "pad_left"); }
      else {
        padsLinked = !(pad_left || pad_right);
        if (pad_left) await usePieceImage(pad_left, "pad_left");
        if (pad_right) await usePieceImage(pad_right, "pad_right");
      }
      syncPieces();
      await render();
    },
    /** Back plate art: "same" | "own" (with a File) | "solid". */
    async backArt(mode, file = null) { await start(); backMode = mode; if (mode === "same") sameBack(true); if (file) await usePieceImage(file, "back"); syncPieces(); await render(); },
    async printDecals(on = true) { await start(); printDecals = on; syncDecalCard(); await render(); },
    addText: async (text) => { await start(); $("sm-text").value = text; await addText(); await render(); },
    side: (s) => view3d?.side(s),
    /** The 3D preview's GPU release (as Controller3D.gpu): { released, release() (now, if off screen) }. */
    gpu: { get released() { return !!view3d?.released; }, release: () => view3d?.release() ?? false },
    view: (v) => pane.querySelector(`[data-v="${v}"]`)?.click(),
    exportFiles,
  };
})();
