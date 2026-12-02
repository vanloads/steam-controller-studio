// Trackpad jingles card, appended to the Haptic Audio view. Rust: features/jingles.rs.
(() => {
  const { invoke } = Studio;
  const host = document.querySelector("#audio-view .audio-inner");
  const card = document.createElement("div");
  card.className = "card";
  card.innerHTML = `<h3>Trackpad jingles</h3>
    <p class="hx-help">Short designed tones on the two trackpads, to hear how clear they are.</p>
    <div class="actions" id="jg-list"></div>
    <div class="play-status" id="jg-status"></div>`;
  host.insertBefore(card, host.querySelector(".note"));
  const status = card.querySelector("#jg-status");
  const list = card.querySelector("#jg-list");
  invoke("list_jingles").then((js) => {
    for (const j of js) {
      const b = document.createElement("button");
      b.innerHTML = '<span class="icon">music_note</span>';
      b.append(j.name);
      b.title = `${j.duration_ms} ms`;
      b.addEventListener("click", async () => {
        status.textContent = "";
        try { await invoke("play_jingle", { id: j.id }); } catch (e) { status.textContent = String(e); }
      });
      list.append(b);
    }
  }).catch((e) => { status.textContent = String(e); }).finally(() => {
    const stop = document.createElement("button");
    stop.className = "ghost";
    stop.id = "jg-stop";
    stop.innerHTML = '<span class="icon">stop</span>Stop';
    stop.addEventListener("click", () => invoke("stop_jingle"));
    list.append(stop);
  });
})();
