// First start: what this app is, once, on the Controller page. "Got it" is remembered.
(() => {
  const KEY = "studio.welcomeSeen";
  try { if (localStorage.getItem(KEY)) return; } catch {}
  const box = document.createElement("div");
  box.className = "beta-note";
  box.id = "welcome";
  box.setAttribute("role", "note");
  box.innerHTML = `<span><b>Before you start.</b> This is a free, open-source experiment started by one person, and it is still
    being built. Expect bugs: report them on GitHub and they will be fixed as fast as possible. Keep a mouse or keyboard
    nearby, because a remap can change what the controller does on your desktop. To stop remaps, turn off
    <b>Send key &amp; mouse remaps</b> below. <button type="button" class="act-chip-btn" id="welcome-ok">Got it</button></span>`;
  document.querySelector("aside.side").prepend(box);
  box.querySelector("#welcome-ok").onclick = () => {
    try { localStorage.setItem(KEY, "1"); } catch {}
    box.remove();
  };
})();
