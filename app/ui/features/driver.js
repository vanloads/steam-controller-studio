// Controller page: Install / Update / Remove buttons for the scpad driver (Windows), with what it
// does to the PC spelled out before anything runs. Rust side: features/driver.rs.
(() => {
  const { invoke, $, toast } = Studio;
  const box = document.createElement("div");
  box.className = "act-actions";
  box.hidden = true;
  box.innerHTML = `
    <button type="button" class="act-chip-btn" id="drv-install"><span class="icon">add</span><span></span></button>
    <button type="button" class="act-chip-btn" id="drv-remove"><span class="icon">delete</span>Remove driver…</button>`;
  $("pad-status").after(box);

  const dlg = document.createElement("dialog");
  dlg.className = "act-dialog";
  dlg.innerHTML = `<form method="dialog"><h3></h3><div class="act-hint drv-text"></div>
    <div class="act-actions"><button type="button" class="ghost drv-no">Cancel</button><button type="button" class="primary drv-yes"></button></div></form>`;
  document.body.append(dlg);

  const INSTALL = `
    <p><b>You only need this if you want games to see a controller.</b> Key and mouse remaps, trackpads, gyro mouse,
      haptics, designs and the Skin Maker work without it.</p>
    <p><b>What happens on this PC</b></p>
    <ul>
      <li>Windows asks for administrator rights once, and a window shows each step.</li>
      <li>The driver isn't signed by a company yet (beta). So a certificate is made on this PC, used to sign the driver,
        and <b>added to this PC's trusted root certificates</b>. Its private key is deleted first, and the install stops if
        that fails.</li>
      <li>Two small user-mode drivers are installed (no kernel code). A copy is kept in C:\\ProgramData\\scpad.</li>
    </ul>
    <p><b>Before you go on</b></p>
    <ul>
      <li>Not every game works with it. See the games list on GitHub.</li>
      <li>Don't use it in games whose rules or anti-cheat forbid virtual controllers. Your account is your responsibility.</li>
      <li>Work or school PCs may block it. It is an experiment with very little testing.</li>
      <li>Uninstalling Studio does <b>not</b> remove the driver. Use Remove driver first.</li>
    </ul>`;
  const REMOVE = `<p>This removes both drivers, the certificate and C:\\ProgramData\\scpad. Games stop seeing the virtual
    controller. Close games that are using it first. Windows asks for administrator rights once.</p>`;

  let info = null;
  async function refresh() {
    info = await invoke("get_driver_info");
    box.hidden = !info?.windows || !info.bundled;
    if (box.hidden) return;
    $("drv-install").lastElementChild.textContent = info.installed ? "Reinstall or update driver…" : "Install driver…";
    $("drv-remove").hidden = !info.installed;
  }

  function ask(title, html, yes, cmd, done) {
    dlg.querySelector("h3").textContent = title;
    dlg.querySelector(".drv-text").innerHTML = html;
    const b = dlg.querySelector(".drv-yes");
    b.textContent = yes;
    b.onclick = async () => {
      dlg.close();
      box.querySelectorAll("button").forEach((x) => (x.disabled = true));
      try {
        toast((await invoke(cmd)) ? `${done} Restart Windows to finish.` : done);
      } catch (e) {
        toast(String(e), 9000);
      }
      box.querySelectorAll("button").forEach((x) => (x.disabled = false));
      refresh();
    };
    dlg.showModal();
  }
  dlg.querySelector(".drv-no").onclick = () => dlg.close();
  $("drv-install").onclick = () => ask("Install the scpad driver (beta)", INSTALL, "Install", "install_driver", "The scpad driver is installed.");
  $("drv-remove").onclick = () => ask("Remove the scpad driver", REMOVE, "Remove", "remove_driver", "The scpad driver is removed.");
  refresh().catch(() => {});
})();
