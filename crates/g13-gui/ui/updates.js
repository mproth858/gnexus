"use strict";
(() => {
  if (OVERLAY || ON_LINUX) return;
  const check = $("#update-check");
  const install = $("#update-install");
  const shortcut = $("#update-available");
  const status = $("#update-status");
  let version = null;
  let busy = false;
  let lastCheck = 0;

  function showRelease(value) {
    version = value;
    shortcut.classList.toggle("hidden", !value);
    install.classList.toggle("hidden", !value);
    if (value) shortcut.textContent = `Update to ${value}`;
  }
  function lock(value) {
    busy = value;
    check.disabled = value;
    install.disabled = value;
  }
  async function checkRelease() {
    if (busy) return;
    lastCheck = Date.now();
    lock(true);
    status.textContent = "Checking GitHub for updates…";
    try {
      showRelease(await invoke("check_update"));
      status.textContent = version ? `Version ${version} is available. Save any open edits before installing.` : "G Nexus is up to date.";
    } catch (error) {
      status.textContent = `Couldn’t check GitHub. You can try again. ${error}`;
    } finally { lock(false); }
  }
  check.onclick = checkRelease;
  shortcut.onclick = async () => { await openSettings(); showSettingsTab("about"); };
  install.onclick = async () => {
    if (!version || busy) return;
    lock(true);
    status.textContent = `Downloading and verifying version ${version}…`;
    try {
      await invoke("install_update", {version});
      status.textContent = "Starting the installer…";
    } catch (error) {
      showRelease(null);
      status.textContent = `Update failed. Check for updates to retry. ${error}`;
    } finally { lock(false); }
  };
  function automaticCheck() {
    if (!document.hidden && Date.now() - lastCheck >= 6 * 60 * 60 * 1000) checkRelease();
  }
  automaticCheck();
  setInterval(automaticCheck, 6 * 60 * 60 * 1000);
  document.addEventListener("visibilitychange", automaticCheck);
})();
