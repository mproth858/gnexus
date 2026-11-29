// Single physical pedal, scoped to the app-wide profile shown when editing began.
"use strict";
const FootSwitch = {
  status: null, scope: "", mode: "original", action: null, dirty: false, saving: false, message: "",

  init() {
    $("#fs-mode").addEventListener("change", e => {
      this.mode = e.target.value;
      this.edited();
    });
    $("#fs-sequence").addEventListener("input", () => this.edited());
    $("#fs-discard").addEventListener("click", () => this.reset());
    $("#fs-save").addEventListener("click", () => this.save());
    $("#fs-pick").addEventListener("click", () => {
      const scope = this.scope;
      const profile = this.profile(scope);
      if (profile?.game_catalog_id) S.pickerTab = "games";
      openPickerFor({
        device: "pedal", label: "FS22 pedal", sub: profile?.name || scope,
        gameCatalogId: profile?.game_catalog_id,
        get: () => this.action,
        set: action => {
          this.scope = scope;
          this.action = action;
          this.mode = action == null ? "original" : "action";
          this.edited();
        },
      });
    });
  },
  profile(id) {
    return Razer.library?.controls?.profiles.find(p => p.id === id);
  },
  update(status) {
    if (!status) return;
    this.status = status;
    if (!this.dirty && !this.saving) this.reset();
    else this.render();
    refreshDeviceVisibility();
    if (OVERLAY && document.body.classList.contains("pedal-mode")) renderOverlayHead();
  },
  reset() {
    this.scope = this.status?.app_profile || "";
    const saved = this.status?.assignment;
    this.mode = saved?.sequence ? "sequence" : saved ? "action" : "original";
    this.action = this.mode === "action" ? saved : null;
    $("#fs-sequence").value = saved?.sequence?.join(" ") || "";
    this.dirty = false;
    this.message = "";
    this.render();
  },
  edited() {
    this.dirty = true;
    this.message = "";
    this.render();
  },
  sequence() {
    return $("#fs-sequence").value.trim().split(/\s+/).filter(Boolean).map(canonicalKey);
  },
  issue() {
    if (this.scope !== this.status?.app_profile) return "Return to the app profile you were editing, or discard these edits.";
    if (this.mode === "action" && !this.action) return "Choose an action to save.";
    if (this.mode !== "sequence") return "";
    const keys = this.sequence();
    if (!keys.length || keys.length > 38) return "Enter 1 to 38 keys.";
    const unknown = keys.find(k => !ALL_CODES.includes(k) || MODIFIERS.includes(k) || MEDIA.some(([code]) => code === k));
    return unknown ? `Choose an individual keyboard key in place of “${unknown}”.` : "";
  },
  render() {
    const status = this.status;
    if (!status) return;
    const mismatch = this.scope !== status.app_profile;
    const locked = this.saving || mismatch || !status.connected;
    $("#fs-profile").textContent = this.profile(this.scope)?.name || this.scope;
    $("#fs-onboard").textContent = status.onboard || (status.error ? "Unavailable" : "Reading…");
    $("#fs-mode").value = this.mode;
    $("#fs-mode").disabled = locked;
    const choose = $("#fs-pick");
    choose.hidden = this.mode !== "action";
    choose.disabled = locked;
    choose.textContent = this.action ? actionLabel(this.action) : "Choose action";
    $("#fs-keys").hidden = this.mode !== "sequence";
    $("#fs-sequence").disabled = locked;
    const issue = this.issue();
    $("#fs-save").disabled = locked || !!issue || (!this.dirty && !status.error);
    $("#fs-discard").disabled = this.saving || !this.dirty;
    $("#fs-feedback").textContent = this.saving ? "Writing to pedal…" : issue || this.message || status.error || "";
  },
  async save() {
    if (!this.status?.connected || this.saving || this.issue()) return;
    const scope = this.scope;
    const assignment = this.mode === "sequence" ? {sequence:this.sequence()} : this.mode === "action" ? this.action : null;
    this.saving = true;
    this.message = "";
    this.render();
    try {
      const saved = await invoke("save_footswitch", {appProfile:scope, assignment});
      if (this.status.app_profile === scope) this.status = saved;
      this.reset();
      this.message = "Assignment saved and verified on the pedal.";
    } catch (e) {
      this.message = String(e);
    } finally {
      this.saving = false;
      this.render();
    }
  },
};
