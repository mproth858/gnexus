"use strict";
// Display order from the thumb side, with the front of the mouse on the left.
// IDs in the stored profile always refer to the firmware button, never its grid index.
const NAGA_PLATES = {
  3: {first:64, rows:[[3,6,9,12], [2,5,8,11], [1,4,7,10]]},
  4: {first:80, rows:[[2,4,6], [1,3,5]]},
  1: {first:74, rows:[[1,2]]},
};
const NAGA_TOP = [[1,"Left click"],[2,"Right click"],[3,"Wheel click"],[9,"Wheel up"],[10,"Wheel down"],
  [52,"Tilt left"],[53,"Tilt right"],[106,"Scroll-mode button"],[96,"DPI button"]];
const NAGA_ASSIGNMENTS = {
  original:"Original", disabled:"Disabled", action:"Key / shortcut / mouse / macro / game command",
  dpi_up:"DPI up", dpi_down:"DPI down", dpi_cycle:"Cycle DPI", dpi_default:"Default DPI",
  dpi_shift:"DPI shift (hold)", profile_next:"Next profile", profile_previous:"Previous profile",
};
function nagaFixedButton(id) { return id===1 || id===106; }
function nagaBinding(profile,id) {
  const action=profile.buttons[id];
  if(nagaFixedButton(id) || !Object.hasOwn(profile.buttons,id))return {kind:"original",label:"Original"};
  if(action===null)return {kind:"disabled",label:"Disabled"};
  const kind=action.special || "action";
  return {kind,label:kind==="action"?actionLabel(action):NAGA_ASSIGNMENTS[kind] || actionLabel(action)};
}
const Razer = {
  status: null, dirty: false, sending: false, revision: 0,
  controls: null, controlsDirty: false, controlsSending: false, controlsRevision: 0, selected: "default", view: 3,
  surface:"side", sideButton:64, topButton:3,
  copies:{},
  profileDefault() { return {id:"default",name:"Default",game_catalog_id:null,apps:[],dpi:[400,800,1600,3200,6400],default_stage:2,shift_dpi:400,polling:null,buttons:{},macros:{}}; },
  controlsDefault() { return {enabled:false,automatic:true,default_profile:"default",selected_profile:"default",plate:0,profiles:[this.profileDefault()]}; },
  controlsCopy(controls) {
    const copy=structuredClone(controls || this.controlsDefault());
    for(const profile of copy.profiles)delete profile.buttons[106];
    return copy;
  },
  profile() { return this.controls?.profiles.find(p=>p.id===this.selected) || this.controls?.profiles[0]; },
  init() {
    this.initControls();
    document.addEventListener("devices-changed",()=>this.renderLinks());
    $("#app-manage").onclick=()=>{this.renderLinks();openSheet("#app-profiles");};
    $("#app-save").onclick=()=>this.saveControls();
    $("#app-discard").onclick=()=>$("#naga-discard").click();
    $("#app-switch").onchange=e=>{
      const value=e.target.value;
      this.controls.automatic=value==="@auto";
      if(!this.controls.automatic){this.controls.selected_profile=value;this.selected=value;}
      this.changed(true);this.saveControls();
    };
    $("#app-device-links").onchange=e=>{
      const key=e.target.dataset.link;if(!key)return;
      (this.profile().links??={})[key]=e.target.value===""?null:JSON.parse(e.target.value);
      this.changed();
    };
    for (const id of ["razer-enabled", "razer-logo", "razer-panel", "razer-brightness"]) {
      $("#" + id).addEventListener("input", () => { this.dirty = true; this.render(); });
    }
    $("#razer-reset").addEventListener("click", () => { this.dirty = false; this.render(); });
    $("#razer-save").addEventListener("click", async () => {
      if (this.sending || !this.status?.connected) return;
      const settings = { enabled:$("#razer-enabled").checked, brightness:+$("#razer-brightness").value,
        colors:{4:$("#razer-logo").value,5:$("#razer-panel").value} };
      this.sending = true; this.revision = this.status.revision; this.render();
      try { await invoke("set_razer_lighting", {settings,appProfile:this.lightingScope}); }
      catch (error) { this.sending = false; toast(String(error), true); this.render(); }
    });
  },
  async refreshProfiles() {
    const token=this.fetchToken=(this.fetchToken||0)+1;
    try {const snapshot=await invoke("get_app_profiles");if(token===this.fetchToken)this.updateProfiles(snapshot);}
    catch(error){toast(String(error),true);}
  },
  updateProfiles(snapshot) {
    if(this.library && snapshot.revision<this.library.revision)return;
    const changed=this.lastActive!==snapshot.active;
    if(changed && this.controlsSending)this.followSaved=true;
    if(!changed && this.library?.revision===snapshot.revision && !this.controlsSending && !this.controlsDirty && !this.forceProfileRender)return;
    this.forceProfileRender=false;
    this.lastActive=snapshot.active;this.library=snapshot;
    if (document.body.classList.contains("pedal-mode")) FootSwitch.render();
    if(!this.controlsDirty && !this.controlsSending){
      if((changed || this.followSaved) && !this.macroEd?.recording && !this.macroEd?.recordBusy &&
        !(S.pick?.device==="naga" && $("#picker").classList.contains("open")) && !$("#app-profiles").classList.contains("open"))
        this.selected=snapshot.active;
      this.followSaved=false;
      if(changed && $("#app-profiles").classList.contains("open") && this.renderedRevision===snapshot.revision) {
        this.renderControlsState();return;
      }
      this.renderedRevision=snapshot.revision;
      this.controls=this.controlsCopy(snapshot.controls);this.renderControls();
    }
    this.renderControlsState();
  },
  update(status) {
    if (!status) return;
    this.status = status;
    if (this.sending && (status.revision > this.revision || !status.connected)) {
      this.sending = false;
      if (!status.error && status.connected) this.dirty = false;
      toast(status.message || "Naga disconnected", status.error || !status.connected);
    }
    this.render();
  },
  render() {
    const s = this.status;
    if (!this.dirty && !this.sending && s) {
      this.lightingScope=s.app_profile;
      $("#razer-enabled").checked = s.settings.enabled;
      $("#razer-logo").value = s.settings.colors[4];
      $("#razer-panel").value = s.settings.colors[5];
      $("#razer-brightness").value = s.settings.brightness;
    }
    $$('.dev-tabs [data-dev="razer"]').forEach(tab => tab.classList.toggle("off", !s?.connected));
    refreshDeviceVisibility();
    $("#razer-state").textContent = s?.connected ? `${s.connection} connected` : "Wake or connect your Naga V2 Pro";
    $("#razer-brightness-value").textContent = $("#razer-brightness").value + "%";
    const unavailable = !s?.connected || this.sending || s?.synapse_running;
    for (const id of ["razer-enabled", "razer-logo", "razer-panel", "razer-brightness"]) $("#" + id).disabled = unavailable;
    $("#razer-save").disabled = unavailable || this.lightingScope!==s?.app_profile || (!this.dirty && (!s?.settings.enabled || s?.lighting_active));
    $("#razer-reset").disabled = this.sending || !this.dirty;
    $("#razer-feedback").textContent = this.sending ? "Confirming mouse lighting…" : this.dirty && this.lightingScope!==s?.app_profile ? "Return to the app profile you were editing, or discard these lighting edits." : this.dirty ? "Unsaved lighting changes" : s?.message || "Choose your saved colors";
    $("#razer-feedback").classList.toggle("error", !!s?.error);
    this.renderControlsState();
  },
  changed(rebuild=false) { if(!this.controlsDirty)this.editRevision=this.library?.revision;this.controlsDirty=true;if(rebuild)this.renderControls();this.renderControlsState(); },
  initControls() {
    this.controls=this.controlsDefault();
    this.macroEd=new MacroEditor({list:$("#naga-macro-list"),edit:$("#naga-macro-edit"),get:()=>this.profile()?.macros,
      set:macros=>{this.profile().macros=macros;},changed:()=>{this.changed();this.renderButtons();},
      recordingChanged:()=>this.renderControlsState(),
      renamed:(old,name)=>this.renameMacro(old,name),deleted:name=>this.renameMacro(name,null)});
    const bind=(id,fn)=>$("#naga-"+id).addEventListener("change",e=>{fn(e.target);this.changed();});
    bind("enabled",e=>this.controls.enabled=e.checked);
    bind("automatic",e=>this.controls.automatic=e.checked);
    bind("default",e=>this.controls.default_profile=e.value);
    bind("manual",e=>{this.controls.selected_profile=e.value;this.controls.automatic=false;$("#naga-automatic").checked=false;});
    bind("plate",e=>this.controls.plate=+e.value);
    bind("name",e=>{this.profile().name=e.value;this.renderProfileOptions();});
    bind("apps",e=>this.profile().apps=e.value.split(/[,;\n]/).map(a=>a.trim()).filter(Boolean));
    bind("shift",e=>{this.profile().shift_dpi=+e.value;this.renderButtons();});
    bind("polling",e=>this.profile().polling=e.value?+e.value:null);
    $("#naga-profile").addEventListener("change",e=>{this.macroEd.abort();this.selected=e.target.value;this.renderControls();});
    $("#naga-view").addEventListener("change",e=>{
      this.view=+e.target.value;this.sideButton=NAGA_PLATES[this.view].first;this.surface="side";this.renderButtons();
    });
    $("#naga-add").addEventListener("click",()=>this.addProfile(false));
    $("#naga-games").addEventListener("click",()=>{
      openSheet("#game-profiles");
      GameCommands.mount($("#game-profile-browser"),true,{device:"naga",preferredId:this.profile()?.game_catalog_id,
        createProfile:game=>this.createGameProfile(game)});
    });
    $("#naga-copy").addEventListener("click",()=>this.addProfile(true));
    $("#naga-delete").addEventListener("click",async()=>{
      if(this.controls.profiles.length<=1)return;
      const p=this.profile();if(!await ask(`Delete “${p.name}”?`,"Its button assignments and macros will be removed from this draft.",{confirmOnly:true,ok:"Delete"}))return;
      this.macroEd.abort();this.controls.profiles=this.controls.profiles.filter(x=>x.id!==p.id);this.selected=this.controls.profiles[0].id;
      for(const field of ["default_profile","selected_profile"])if(this.controls[field]===p.id)this.controls[field]=this.selected;
      this.changed(true);
    });
    $("#naga-use").addEventListener("click",()=>{this.controls.selected_profile=this.profile().id;this.controls.automatic=false;this.changed(true);this.saveControls();});
    $("#naga-save").addEventListener("click",()=>this.saveControls());
    $("#naga-discard").addEventListener("click",()=>{this.macroEd.abort();this.controlsDirty=false;this.copies={};this.controls=this.controlsCopy(this.library?.controls);this.renderControls();});
    $("#naga-stage-add").addEventListener("click",()=>{const p=this.profile();if(p.dpi.length<5){p.dpi.push(p.dpi.at(-1));this.changed(true);}});
    $("#naga-dpi").addEventListener("change",e=>{const p=this.profile(),i=+e.target.dataset.stage;if(e.target.type==="radio")p.default_stage=i;else p.dpi[i]=+e.target.value;this.changed();});
    $("#naga-dpi").addEventListener("click",e=>{const b=e.target.closest("[data-remove-stage]");if(!b)return;const p=this.profile(),i=+b.dataset.removeStage;if(p.dpi.length===1)return;p.dpi.splice(i,1);if(i<p.default_stage)p.default_stage--;p.default_stage=Math.min(p.default_stage,p.dpi.length-1);this.changed(true);});
    $(".naga-map-tabs").addEventListener("click",e=>{
      const tab=e.target.closest("[data-surface]");if(!tab)return;
      this.surface=tab.dataset.surface;this.renderButtons();
    });
    $("#naga-map-keys").addEventListener("click",e=>{
      const key=e.target.closest("[data-map-key]");if(!key)return;
      if(this.surface==="side")this.sideButton=+key.dataset.mapKey;else this.topButton=+key.dataset.mapKey;
      this.renderButtons();
    });
    $("#naga-assignment").addEventListener("change",e=>{
      const id=+e.target.dataset.button;if(nagaFixedButton(id))return;const p=this.profile(),kind=e.target.value;
      if(kind==="original")delete p.buttons[id];else if(kind==="disabled")p.buttons[id]=null;
      else if(kind==="action"){e.target.value=nagaBinding(p,id).kind;this.pickButton(id);return;}else p.buttons[id]={special:kind};
      this.changed();this.renderButtons();
    });
    $("#naga-pick").addEventListener("click",()=>this.pickButton(this.surface==="side"?this.sideButton:this.topButton));
    this.renderControls();
  },
  addProfile(copy) {
    if(this.controls.profiles.length>=32)return;
    this.macroEd.abort();const p=copy?structuredClone(this.profile()):this.profileDefault();
    const source=p.id;
    p.id="profile-"+crypto.randomUUID();
    if(copy)this.copies[p.id]=this.copies[source] || source;
    p.name=copy?`${p.name} copy`:"New profile";p.apps=[];
    this.controls.profiles.push(p);this.selected=p.id;this.changed(true);
  },
  async createGameProfile(game) {
    const existing=this.controls.profiles.find(p=>p.game_catalog_id===game.id);
    if(existing){await this.macroEd.abort();this.selected=existing.id;this.renderControls();return {name:existing.name,existing:true};}
    if(this.controls.profiles.length>=32)throw new Error("Keep between 1 and 32 app profiles");
    const apps=GameCommands.applicationNames(game);
    if(apps.length>64)throw new Error("This game has more than 64 application names. Create a profile and choose its applications manually.");
    await this.macroEd.abort();
    const base=this.profile(),p=this.profileDefault();
    p.id="profile-"+crypto.randomUUID();p.game_catalog_id=game.id;
    const name=Array.from(game.name.trim() || "Game");
    while(new TextEncoder().encode(name.join("")).length>100)name.pop();
    p.name=name.join("");p.apps=apps;
    for(const field of ["dpi","default_stage","shift_dpi","polling"])p[field]=structuredClone(base[field]);
    this.controls.profiles.push(p);this.selected=p.id;this.changed(true);
    return {name:p.name,existing:false};
  },
  renameMacro(old,name) {
    for(const [id,action] of Object.entries(this.profile().buttons))if(action?.macro===old){if(name)action.macro=name;else delete this.profile().buttons[id];}
    this.changed();this.renderButtons();
  },
  mapButtons() {
    if(this.surface==="top")return NAGA_TOP;
    const plate=NAGA_PLATES[this.view];
    return plate.rows.flat().map(n=>[plate.first+n-1,`Side ${n}`,n]);
  },
  pickButton(id) {
    if(nagaFixedButton(id))return;
    const p=this.profile(),label=this.mapButtons().find(x=>x[0]===id)?.[1];
    if(!label)return;
    if(p.game_catalog_id)S.pickerTab="games";
    openPickerFor({device:"naga",label,sub:`Naga · ${p.name}`,regular:true,gameCatalogId:p.game_catalog_id,get:()=>p.buttons[id]?.special?null:p.buttons[id],
      set:action=>{p.buttons[id]=action;this.changed();this.renderButtons();},macros:()=>p.macros,
      newMacro:()=>this.macroEd.add(),openMacros:()=>{$("#naga-macros").open=true;this.macroEd.render();$("#naga-macro-edit").scrollIntoView({block:"nearest"});}});
  },
  renderLinks() {
    const list=(items,key)=> (items||[]).map((p,i)=>[key==="g13"?p.id:{index:i,name:p.name},p.name||`Profile ${i+1}`]);
    const devices=[
      ["g13","G13",S.connected,list(S.profiles,"g13")],
      ["mouse","Logitech mouse",Mouse.status?.connected,list(Mouse.status?.soft_profiles)],
      ["headset","Headset EQ",Headset.status?.connected,list(Headset.status?.eq_profiles)],
    ];
    const p=this.profile();if(!p)return;
    $("#app-device-links").innerHTML=devices.filter(([, ,connected])=>connected).map(([key,label,,items])=>{
      const saved=p.links?.[key];
      if(saved!=null&&!items.some(([value])=>JSON.stringify(value)===JSON.stringify(saved)))items.push([saved,(saved.name||saved)+" (unavailable)"]);
      const options=items.map(([v,name])=>`<option value="${esc(JSON.stringify(v))}" ${JSON.stringify(v)===JSON.stringify(saved)?"selected":""}>${esc(name)}</option>`).join("");
      return `<label>${label} <select data-link="${key}"><option value="">Match existing profile</option>${options}</select></label>`;
    }).join("");
  },
  renderProfileOptions() {
    $("#naga-map-profile").textContent=this.profile().name;
    const options=this.controls.profiles.map(p=>`<option value="${esc(p.id)}">${esc(p.name)}</option>`).join("");
    for(const [id,value] of [["profile",this.profile().id],["default",this.controls.default_profile],["manual",this.controls.selected_profile]]){$("#naga-"+id).innerHTML=options;$("#naga-"+id).value=value;}
  },
  renderControls() {
    const c=this.controls,p=this.profile();if(!p)return;this.selected=p.id;
    this.renderProfileOptions();this.renderLinks();
    for(const [id,value] of [["name",p.name],["apps",p.apps.join(", ")],["shift",p.shift_dpi],["polling",p.polling??""],["plate",c.plate],["view",this.view]])$("#naga-"+id).value=value;
    $("#naga-enabled").checked=c.enabled;$("#naga-automatic").checked=c.automatic;
    $("#naga-dpi").innerHTML=p.dpi.map((d,i)=>`<div class="naga-dpi-stage"><label title="Default DPI stage"><input aria-label="Default stage ${i+1}" type="radio" name="naga-default-stage" data-stage="${i}" ${i===p.default_stage?"checked":""}>${i+1}</label><input aria-label="DPI stage ${i+1}" type="number" min="100" max="30000" step="50" value="${d}" data-stage="${i}"><button class="ghost" data-remove-stage="${i}" aria-label="Remove DPI stage ${i+1}" ${p.dpi.length===1?"disabled":""}>×</button></div>`).join("");
    $("#naga-stage-add").disabled=p.dpi.length>=5;$("#naga-delete").disabled=c.profiles.length<=1;
    $("#naga-add").disabled=$("#naga-copy").disabled=c.profiles.length>=32;
    const game=typeof GameCommands!=="undefined"?GameCommands.summary?.entries.find(g=>g.id===p.game_catalog_id):null;
    $("#naga-game-actions").textContent=p.game_catalog_id?`Game actions: ${game?.name || p.name}. Choose a button to assign a named action.`:
      "Use Game profiles to start from a game's actions, or choose GAME COMMANDS when assigning a button.";
    this.renderButtons();this.macroEd?.render();this.renderControlsState();
  },
  renderButtons() {
    const p=this.profile();if(!p)return;
    const side=this.surface==="side",plate=NAGA_PLATES[this.view],buttons=this.mapButtons();
    const selected=side?this.sideButton:this.topButton;
    const [id,name,number]=buttons.find(b=>b[0]===selected);
    const grid=$("#naga-map-keys"),focusId=document.activeElement?.dataset.mapKey;
    $("#naga-map-face").classList.toggle("top-view",!side);
    $$(".naga-map-tabs button").forEach(b=>b.setAttribute("aria-pressed",String(b.dataset.surface===this.surface)));
    grid.setAttribute("aria-label",side?`${buttons.length}-button side plate, front of mouse to the left`:"Top buttons and wheel gestures");
    grid.style.setProperty("--cols",plate.rows[0].length);
    grid.style.setProperty("--rows",plate.rows.length);
    grid.innerHTML=buttons.map(([key,label,n])=>{
      const binding=nagaBinding(p,key),fixed=nagaFixedButton(key);
      const text=fixed?"Original · fixed":binding.label;
      const summary=side && binding.kind==="original"?"—":text;
      const title=esc(`${label} · ${text}`);
      return `<button type="button" class="naga-map-key" data-map-key="${key}" data-kind="${binding.kind==="original"?"original":"assigned"}"
        aria-pressed="${id===key}" aria-label="${title}" title="${title}"><span>${n??label}</span><b>${esc(summary)}</b></button>`;
    }).join("");
    if(focusId)grid.querySelector(`[data-map-key="${focusId}"]`)?.focus({preventScroll:true});
    const binding=nagaBinding(p,id),fixed=nagaFixedButton(id);
    $("#naga-map-number").textContent=number??"";
    $("#naga-map-number").hidden=!side;
    $("#naga-map-button").textContent=name;
    $("#naga-map-action").textContent=binding.label;
    const descriptions={
      original:"Uses the mouse’s original assignment.",disabled:"Ignores this button when pressed.",
      dpi_shift:`Uses ${p.shift_dpi} DPI while held, then restores the previous speed.`,
      dpi_up:"Moves up one DPI stage.",dpi_down:"Moves down one DPI stage.",dpi_cycle:"Cycles through the profile’s DPI stages.",
      dpi_default:"Returns to the profile’s default DPI stage.",profile_next:"Switches to the next profile.",profile_previous:"Switches to the previous profile.",
    };
    const description=id===1?"Primary click is reserved.":id===106?"Scroll mode is controlled by the mouse.":
      descriptions[binding.kind] || (p.buttons[id]?.keys?actionLabel(p.buttons[id].keys):"");
    $("#naga-map-description").textContent=description;
    const select=$("#naga-assignment");
    select.dataset.button=id;
    select.setAttribute("aria-label",`${name} assignment`);
    select.innerHTML=Object.entries(fixed?{original:"Original"}:NAGA_ASSIGNMENTS)
      .map(([value,label])=>`<option value="${value}">${label}</option>`).join("");
    select.value=binding.kind;
    select.disabled=fixed || !!this.macroEd?.recording || !!this.macroEd?.recordBusy;
    $("#naga-pick").hidden=fixed;
    $("#naga-pick").textContent=binding.kind==="action"?"Change action…":"Choose action…";
  },
  validateControls() {
    for(const p of this.controls.profiles) {
      if(!p.name.trim() || p.name.length>100)return "Enter a profile name (up to 100 characters)";
      if(p.apps.some(a=>a.length>260 || /[\\/]/.test(a)))return "Use executable names such as game.exe";
      if(!p.dpi.length || p.dpi.length>5 || p.default_stage>=p.dpi.length || [...p.dpi,p.shift_dpi].some(d=>!Number.isInteger(d)||d<100||d>30000))return "DPI values must be whole numbers between 100 and 30000";
    }
    return null;
  },
  async saveControls() {
    if(this.controlsSending)return;const error=this.validateControls();if(error){toast(error,true);return;}
    await this.macroEd.abort();this.controlsSending=true;this.renderControlsState();
    try {
      const snapshot=await invoke("save_app_profiles",{controls:this.controlsCopy(this.controls),copies:{...this.copies},revision:this.controlsDirty?this.editRevision:this.library.revision});
      this.fetchToken=(this.fetchToken||0)+1;
      this.controlsSending=false;this.controlsDirty=false;this.copies={};
      this.forceProfileRender=true;this.updateProfiles(snapshot);toast("App profiles saved");
    } catch(error){this.controlsSending=false;toast(String(error),true);this.renderControlsState();await this.refreshProfiles();}
  },
  renderControlsState() {
    const s=this.status,applying=!!s?.controls_pending,busy=this.controlsSending || applying;
    const recording=this.macroEd?.recording || this.macroEd?.recordBusy;
    const p=this.profile();
    $("#razer-controls").disabled=busy;
    const saved=this.library?.controls;
    $("#app-profile-fields").disabled=this.controlsSending || !!recording || !saved;
    $("#app-switch").disabled=this.controlsSending || !!recording || this.controlsDirty || !saved;
    if(saved) {
      const active=saved.profiles.find(p=>p.id===(this.library.active));
      const opts=`<option value="@auto">Automatic · ${esc(active?.name || "Default")}</option>`+saved.profiles.map(p=>`<option value="${esc(p.id)}">${esc(p.name)}</option>`).join("");
      if(this.switchOptions!==opts){$("#app-switch").innerHTML=opts;this.switchOptions=opts;}
      $("#app-switch").value=saved.automatic?"@auto":saved.selected_profile;
    }
    $("#app-save").disabled=this.controlsSending || !!recording || !saved || !this.controlsDirty;
    $("#app-discard").disabled=$("#app-save").disabled;
    $("#naga-delete").disabled=(this.controls?.profiles.length||0)<=1;
    $("#naga-add").disabled=$("#naga-copy").disabled=(this.controls?.profiles.length||0)>=32;
    $("#app-feedback").textContent=this.controlsSending?"Saving…":this.controlsDirty?"Unsaved profile edits":"";

    $$("#razer-controls input, #razer-controls select, #razer-controls button").filter(e=>!e.closest("#naga-macros")).forEach(e=>{
      e.disabled=!!recording || ["1","106"].includes(e.dataset.button) || (e.hasAttribute("data-remove-stage")&&p?.dpi.length===1) ||
        (e.id==="naga-stage-add"&&p?.dpi.length>=5) || (e.id==="naga-delete"&&this.controls?.profiles.length<=1) ||
        (["naga-add","naga-copy"].includes(e.id)&&this.controls?.profiles.length>=32);
    });
    $("#naga-save").disabled=busy || recording || !this.library;
    $("#naga-discard").disabled=busy || recording || !this.controlsDirty;
    $("#naga-feedback").textContent=applying?"Applying controls to mouse…":busy?"Saving controls…":this.controlsDirty?"Unsaved control changes":s?.controls_error || "Controls saved";
    $("#naga-feedback").classList.toggle("error",!!s?.controls_error&&!this.controlsDirty);
    $("#naga-active").textContent=applying?"Applying controls to mouse…":s?.controls_active?`Active: ${s.active_profile} · ${s.dpi??"—"} DPI · ${({1:2,3:12,4:6})[s.side_plate]||"unknown"}-button plate`:s?.settings.controls?.enabled?(s.synapse_running?"Controls waiting: close Razer Synapse":s.controls_error || "Controls waiting for the mouse"):"Mouse controls are off. You can prepare and save profiles before enabling them.";
    $("#naga-active").classList.toggle("error",!!s?.controls_error);
    $("#naga-last-input").textContent=s?.settings.controls?.enabled?(s.last_input?`Last button: ${s.last_input}`:"Button activity: waiting for a mapped button"):"";
  },
};
