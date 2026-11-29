"use strict";
(() => {
  const devices = {g13:"G13", g915:"G915", mouse:"G502 X PLUS", microphone:"Yeti GX", razer:"Naga V2 Pro"};
  let loaded = false;
  let latest = null;
  let refreshId = 0;
  let selecting = false;
  $("#light-devices").innerHTML = Object.entries(devices).map(([id,name]) => `<label class="toggle"><input type="checkbox" value="${id}"><i></i><span>${name}</span></label>`).join("");
  $("#light-devices").insertAdjacentHTML("afterend",'<p id="light-no-devices" class="muted small-print hidden">No connected lighting devices.</p>');
  const connected=id=>!!deviceAvailability()[id==="g915"?"keyboard":id];
  function filterDevices(){
    $$("#light-devices input").forEach(input=>input.closest("label").classList.toggle("hidden",!connected(input.value)));
    $("#light-no-devices").classList.toggle("hidden",Object.keys(devices).some(connected));
  }
  document.addEventListener("devices-changed",filterDevices);
  filterDevices();
  async function refresh() {
    const settingsOpen = $("#settings").classList.contains("open");
    if (document.hidden || (OVERLAY && !settingsOpen)) return;
    const id = ++refreshId;
    try {
      const status = await invoke("get_lighting");
      if (id !== refreshId) return;
      latest = status;
      const usingSignal = status.signal_requested && status.streaming.some(device => status.settings.devices.includes(device));
      const detail = !status.settings.enabled ? "Bridge off" : status.mode === "auto" ? (usingSignal ? "Using SignalRGB" : "Using G Nexus") :
        status.mode === "signalrgb" && !usingSignal ? "Waiting for stream" : "";
      $("#quick-light-status").textContent = detail;
      for (const button of $$("#quick-light-modes button")) {
        button.disabled = selecting;
        button.setAttribute("aria-pressed", String(button.dataset.mode === status.mode));
      }
      if (!settingsOpen) return;
      if (!loaded) {
        $("#light-enabled").checked = status.settings.enabled;
        $("#light-idle").value = status.settings.idle_minutes;
        $$("#light-devices input").forEach(input => { input.checked = status.settings.devices.includes(input.value); });
        loaded = true;
      }
      $$("#light-modes button").forEach(button => button.classList.toggle("cur", button.dataset.mode === status.mode));
      const streaming = status.streaming.filter(connected).map(id => devices[id]).join(", ") || "none";
      const active = status.streaming.filter(id => connected(id) && status.settings.devices.includes(id));
      const issues = Object.entries(status.device_errors || {}).filter(([id])=>connected(id)).map(([id,error]) => `${devices[id]}: ${error}`).join(". ");
      $("#light-status").textContent = status.error || issues || (!status.settings.enabled ? "Bridge disabled. G Nexus lighting is active." :
        `${status.signal_requested && active.length ? "SignalRGB colors selected" : "G Nexus colors selected"}. SignalRGB streams: ${streaming}. Idle: ${status.idle_seconds == null ? "unavailable" : Math.floor(status.idle_seconds) + "s"}.${!status.idle_supported ? " Automatic idle switching is available on Windows only." : ""}`);
    } catch (error) {
      if (id !== refreshId) return;
      $("#quick-light-status").textContent = "Status unavailable";
      $("#light-status").textContent = String(error);
    }
  }
  $("#light-save").addEventListener("click", async () => {
    const settings = { enabled:$("#light-enabled").checked, idle_minutes:Number($("#light-idle").value), devices:$$("#light-devices input:checked").map(input => input.value) };
    try { await invoke("set_lighting", {settings}); toast("Lighting bridge settings saved"); await refresh(); }
    catch (error) { toast(String(error), true); }
  });
  async function choose(event) {
    const mode = event.target.closest("[data-mode]")?.dataset.mode;
    if (!mode || selecting) return;
    if (event.currentTarget.id === "quick-light-modes" && mode === "signalrgb" && latest && !latest.settings.enabled) {
      await openSettings();
      $('#set-tabs [data-tab="lighting"]').click();
      toast("Enable the bridge, choose devices, and save your settings.");
      return;
    }
    selecting = true;
    ++refreshId;
    try { await invoke("select_lighting", {mode}); }
    catch (error) { toast(String(error), true); }
    finally { selecting = false; await refresh(); }
  }
  $("#quick-light-modes").addEventListener("click", choose);
  $("#light-modes").addEventListener("click", choose);
  $("#light-deck-install").addEventListener("click", async () => {
    try { await invoke("install_stream_deck_action"); }
    catch (error) { toast(String(error), true); }
  });
  // Loading once per settings opening protects unsaved edits from status polls.
  new MutationObserver(() => { if (!$("#settings").classList.contains("open")) loaded = false; else refresh(); })
    .observe($("#settings"), {attributes:true, attributeFilter:["class"]});
  setInterval(refresh, 1000);
  document.addEventListener("visibilitychange", refresh);
  refresh();
})();
