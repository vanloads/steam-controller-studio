// Haptic Audio tab: upload a clip, pick a section, play it on the grip motors and/or as a
// two-voice melody on the trackpads.
(() => {
  const { invoke, listen, $, cssVar } = Studio;
  Studio.tab("audio-view", {
    onShow: () => {
      drawWave();
      if (clip && !decoded) ensureDecoded().catch(() => {}); // ready by the time Play is pressed
    },
  });

  // ---------- State ----------
  let clip = null;            // { name, duration_secs, channels, rate, peaks }
  let sel = null;             // { start, end } in seconds, or null for whole clip
  let progress = null;        // 0..1 during playback
  let playing = false;

  // The Rust side's decoded copy of the clip (tens of MB for a song) is freed while this page
  // is away and nothing is playing or saving; it's decoded again from `source` when needed.
  // The waveform (`clip.peaks`) stays here, so the page looks the same.
  let source = null;          // the File the clip came from
  let decoded = false;        // Rust holds the decoded clip
  let busy = 0;               // plays being started and snippet saves in flight
  let queue = Promise.resolve();
  const serial = (fn) => { const p = queue.then(fn); queue = p.catch(() => {}); return p; };
  const decode = async (file) => {
    const bytes = new Uint8Array(await file.arrayBuffer());
    return invoke("load_audio", bytes, { headers: { "x-filename": encodeURIComponent(file.name) } });
  };
  function ensureDecoded() {
    return serial(async () => {
      if (decoded || !source) return;
      await decode(source);
      decoded = true;
    });
  }
  function maybeRelease() {
    const idle = () => decoded && $("audio-view").hidden && !playing && !busy;
    if (!idle()) return;
    serial(async () => {
      if (!idle()) return;
      await invoke("unload_audio");
      decoded = false;
    }).catch(() => {});
  }
  new MutationObserver(maybeRelease).observe($("audio-view"), { attributes: true, attributeFilter: ["hidden"] });

  const fmtTime = (s) => {
    const m = Math.floor(s / 60);
    const sec = (s - m * 60).toFixed(1).padStart(4, "0");
    return `${m}:${sec}`;
  };

  const segValue = (id) => $(id).querySelector("button.on").dataset.v;
  for (const id of ["routing", "quality", "chain", "grips", "pads"]) {
    $(id).addEventListener("click", (e) => {
      const b = e.target.closest("button");
      if (!b) return;
      $(id).querySelectorAll("button").forEach((x) => x.classList.toggle("on", x === b));
    });
  }
  $("gain").addEventListener("input", () => ($("gain-val").textContent = `${$("gain").value}%`));
  $("bass").addEventListener("input", () => {
    $("bass-val").textContent = $("bass").value === "0" ? "off" : `${$("bass").value} Hz`;
  });

  // ---------- Loading ----------
  async function loadFile(file) {
    if (!file) return;
    $("drop-title").textContent = `Loading ${file.name}…`;
    $("drop-sub").textContent = "Decoding audio";
    try {
      clip = await serial(async () => {
        const info = await decode(file);
        source = file;
        decoded = true;
        return info;
      });
      sel = null;
      progress = null;
      $("clip").hidden = false;
      $("clip-name").textContent = clip.name;
      $("clip-meta").textContent =
        `${fmtTime(clip.duration_secs)} · ${clip.channels === 1 ? "mono" : clip.channels === 2 ? "stereo" : clip.channels + " channels"} · ${clip.rate} Hz`;
      $("drop-title").textContent = "Drop another file to replace it";
      $("drop-sub").textContent = "or click to choose one";
      setStatus("");
      updateSel();
      drawWave();
    } catch (e) {
      $("drop-title").textContent = "Couldn't read that file";
      $("drop-sub").textContent = String(e);
    }
  }

  $("file-input").addEventListener("change", (e) => loadFile(e.target.files[0]));
  const drop = $("drop");
  drop.addEventListener("dragover", (e) => { e.preventDefault(); drop.classList.add("over"); });
  drop.addEventListener("dragleave", () => drop.classList.remove("over"));
  drop.addEventListener("drop", (e) => {
    e.preventDefault();
    drop.classList.remove("over");
    loadFile(e.dataTransfer.files[0]);
  });
  // Dropping anywhere else in the window shouldn't navigate away.
  window.addEventListener("dragover", (e) => e.preventDefault());
  window.addEventListener("drop", (e) => e.preventDefault());

  // ---------- Waveform ----------
  const canvas = $("wave");

  function drawWave() {
    if (!clip || canvas.offsetParent === null) return;
    const dpr = window.devicePixelRatio || 1;
    const w = canvas.clientWidth, h = canvas.clientHeight;
    canvas.width = w * dpr;
    canvas.height = h * dpr;
    const g = canvas.getContext("2d");
    g.scale(dpr, dpr);
    g.clearRect(0, 0, w, h);

    const dur = clip.duration_secs;
    const x = (t) => (t / dur) * w;
    if (sel) {
      g.fillStyle = cssVar("--accent-soft");
      g.fillRect(x(sel.start), 0, x(sel.end) - x(sel.start), h);
    }
    const peaks = clip.peaks;
    const bar = w / peaks.length;
    const inside = cssVar("--accent"), outside = cssVar("--btn-edge");
    for (let i = 0; i < peaks.length; i++) {
      const t = (i / peaks.length) * dur;
      const inSel = !sel || (t >= sel.start && t <= sel.end);
      g.fillStyle = inSel ? inside : outside;
      const ph = Math.max(1, peaks[i] * (h - 12));
      g.fillRect(i * bar, (h - ph) / 2, Math.max(1, bar - 0.5), ph);
    }
    if (progress != null) {
      const s = sel ? sel.start : 0, e = sel ? sel.end : dur;
      const px = x(s + (e - s) * progress);
      g.fillStyle = cssVar("--pressed");
      g.fillRect(px - 1, 0, 2, h);
    }
  }
  window.addEventListener("resize", drawWave);

  function updateSel() {
    $("clip-sel").textContent = sel
      ? `Selected ${fmtTime(sel.start)} – ${fmtTime(sel.end)} (${(sel.end - sel.start).toFixed(1)} s)`
      : "Whole clip selected";
  }

  let dragFrom = null;
  const timeAt = (e) => {
    const r = canvas.getBoundingClientRect();
    return Math.min(1, Math.max(0, (e.clientX - r.left) / r.width)) * clip.duration_secs;
  };
  canvas.addEventListener("mousedown", (e) => {
    if (!clip || playing) return;
    dragFrom = timeAt(e);
  });
  window.addEventListener("mousemove", (e) => {
    if (dragFrom == null) return;
    const t = timeAt(e);
    if (Math.abs(t - dragFrom) > clip.duration_secs * 0.005) {
      sel = { start: Math.min(t, dragFrom), end: Math.max(t, dragFrom) };
      updateSel();
      drawWave();
    }
  });
  window.addEventListener("mouseup", (e) => {
    if (dragFrom == null) return;
    const t = timeAt(e);
    if (Math.abs(t - dragFrom) <= clip.duration_secs * 0.005) sel = null; // a click clears
    dragFrom = null;
    updateSel();
    drawWave();
  });

  // ---------- Playback ----------
  const setStatus = Studio.statusLine($("play-status"), "play-status");

  function setPlaying(on) {
    playing = on;
    $("play-btn").hidden = on;
    $("stop-btn").hidden = !on;
    if (!on) maybeRelease();
  }

  $("play-btn").addEventListener("click", async () => {
    if (!clip) return;
    busy++;
    try {
      await ensureDecoded();
      const r = await invoke("play_audio", {
        req: {
          routing: segValue("routing"),
          quality: segValue("quality"),
          gain: Number($("gain").value) / 100,
          bassCut: Number($("bass").value),
          chain: segValue("chain"),
          grips: segValue("grips") === "on",
          pads: segValue("pads"),
          startSecs: sel ? sel.start : 0,
          endSecs: sel ? sel.end : null,
        },
      });
      setPlaying(true);
      progress = 0;
      setStatus(r.status || `Playing at ${r.rate / 1000} kHz, ${r.bits}${r.grips}${r.pads ? " + trackpad melody" : ""}…`);
      drawWave();
    } catch (e) {
      setStatus(String(e), "err");
    } finally {
      busy--;
      maybeRelease();
    }
  });
  $("stop-btn").addEventListener("click", () => invoke("stop_audio"));

  listen("audio-progress", (e) => {
    progress = e.payload.progress;
    drawWave();
  });
  listen("audio-done", (e) => {
    const d = e.payload;
    setPlaying(false);
    progress = null;
    drawWave();
    setStatus(d.message, d.ok ? (d.underruns ? "" : "ok") : "err");
  });


  // ---------- Snippets (saved sections, playable from buttons: features/snippets.rs) ----------
  Studio.css(`
  .snip-save { display: flex; flex-wrap: wrap; align-items: center; gap: var(--sp-2); margin-top: var(--sp-4); }
  .snip-save input { min-width: 200px; flex: 0 1 260px; }
  .snip-list li input { height: var(--ctl-h-sm); min-width: 200px; flex: 1 1 160px; }
  .snip-save-hint { font-size: var(--fs-sm); line-height: var(--lh-sm); color: var(--text-help); }
  .snippets { display: grid; gap: var(--sp-3); }
  .snip-list { list-style: none; margin: 0; padding: 0; display: grid; gap: var(--sp-2); }
  .snip-list li { display: flex; align-items: center; gap: var(--sp-2) var(--sp-3); flex-wrap: wrap; padding: var(--sp-2) var(--sp-3); border-radius: var(--md-shape-lg);
    background: var(--tag-bg); }
  .snip-list .snip-name { font-weight: 500; flex: 1 1 160px; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .snip-list .snip-meta { font-size: var(--fs-xs); line-height: var(--lh-xs); color: var(--text-help); flex: 2 1 220px; }
  .snip-list li.playing { outline: 2px solid var(--accent); outline-offset: -2px; }
  .snip-list button { height: var(--ctl-h-sm); padding: 0 var(--sp-3); font-size: var(--fs-md); }
  .snip-list button .icon { font-size: 18px; }
  `);

  let snippets = [];
  let snipPlaying = null;
  const ROUTING_NAMES = { left: "left grip", right: "right grip", both: "both grips", stereo: "stereo" };
  const snipStatus = Studio.statusLine($("snip-status"), "play-status");

  function renderSnippets() {
    const list = $("snip-list");
    list.innerHTML = "";
    $("snip-empty").hidden = snippets.length > 0;
    for (const sn of snippets) {
      const st = sn.settings ?? {};
      const li = document.createElement("li");
      li.classList.toggle("playing", snipPlaying === sn.id);
      li.innerHTML = `<span class="snip-name"></span>
        <span class="snip-meta"></span>
        <button class="primary" data-a="play" title="Play on the controller"><span class="icon">play_arrow</span>Play</button>
        <button class="ghost" data-a="rename"><span class="icon">edit</span>Rename</button>
        <button class="ghost" data-a="delete"><span class="icon">delete</span>Delete</button>`;
      li.querySelector(".snip-name").textContent = sn.name;
      li.querySelector(".snip-name").title = sn.source ? `From ${sn.source}` : sn.name;
      li.querySelector(".snip-meta").textContent =
        `${sn.duration_secs.toFixed(1)} s · ${ROUTING_NAMES[st.routing] ?? st.routing} · ${st.chain === "legacy" ? "Original" : "Clear"} · bass cut ${st.bass_cut ? `${st.bass_cut} Hz` : "off"} · ${Math.round((st.gain ?? 1) * 100)}%`;
      li.querySelector('[data-a="play"]').onclick = async () => {
        try {
          await invoke("snippet_play", { id: sn.id });
          snipPlaying = sn.id;
          snipStatus(`Playing “${sn.name}”…`);
          renderSnippets();
        } catch (e) {
          snipStatus(String(e), "err");
        }
      };
      li.querySelector('[data-a="rename"]').onclick = () => startRename(li, sn);
      li.querySelector('[data-a="delete"]').onclick = async () => {
        if (!confirm(`Delete “${sn.name}”? Buttons that play it will do nothing until you bind another sound.`)) return;
        snippets = await invoke("delete_snippet", { id: sn.id });
        renderSnippets();
      };
      list.append(li);
    }
  }

  function startRename(li, sn) {
    const name = li.querySelector(".snip-name");
    const input = document.createElement("input");
    input.value = sn.name;
    input.maxLength = 60;
    input.setAttribute("aria-label", "New name");
    name.replaceWith(input);
    input.focus();
    input.select();
    let done = false;
    const finish = async (save) => {
      if (done) return;
      done = true;
      if (save && input.value.trim() && input.value.trim() !== sn.name) {
        try {
          snippets = await invoke("rename_snippet", { id: sn.id, name: input.value });
        } catch (e) {
          snipStatus(String(e), "err");
        }
      }
      renderSnippets();
    };
    input.addEventListener("keydown", (e) => {
      e.stopPropagation(); // not a remap target, not controller navigation
      if (e.key === "Enter") finish(true);
      if (e.key === "Escape") finish(false);
    });
    input.addEventListener("blur", () => finish(true));
  }

  $("snip-name").addEventListener("keydown", (e) => {
    e.stopPropagation();
    if (e.key === "Enter") $("snip-save-btn").click();
  });
  $("snip-save-btn").addEventListener("click", async () => {
    if (!clip) return;
    const btn = $("snip-save-btn");
    btn.disabled = true;
    $("snip-save-hint").textContent = "Saving…";
    busy++;
    try {
      await ensureDecoded();
      const sn = await invoke("save_snippet", {
        name: $("snip-name").value,
        startSecs: sel ? sel.start : 0,
        endSecs: sel ? sel.end : null,
        settings: {
          routing: segValue("routing"),
          chain: segValue("chain"),
          bass_cut: Number($("bass").value),
          gain: Number($("gain").value) / 100,
        },
        source: clip.name,
      });
      $("snip-name").value = "";
      $("snip-save-hint").textContent = `Saved “${sn.name}”. Bind it on the Controller page: remap a button, then use Or play a sound.`;
    } catch (e) {
      $("snip-save-hint").textContent = String(e);
    } finally {
      btn.disabled = false;
      busy--;
      maybeRelease();
    }
  });

  listen("snippets-changed", (e) => {
    snippets = e.payload;
    renderSnippets();
  });
  listen("snippet-done", (e) => {
    if (snipPlaying !== e.payload.id) return;
    snipPlaying = null;
    snipStatus(e.payload.ok ? "" : e.payload.message, e.payload.ok ? "" : "err");
    renderSnippets();
  });
  invoke("list_snippets").then((l) => { snippets = l; renderSnippets(); }).catch(() => {});
})();
