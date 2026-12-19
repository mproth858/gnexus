// Fake Tauri back-end, loaded only when the page is opened in a plain browser
// (UI development without the app or the G13). Not used by the real app.
"use strict";
(() => {
  const profiles = {
    demo: {
      name: "Demo", default: true, rules: [],
      banks: {
        M1: { color: "#FF8000", G1: "Escape", G2: "1", G3: "2", G4: "3", G5: "4", G6: "5", G7: "6", G8: "Tab", G9: "Q",
          G10: "W", G11: "E", G12: "R", G13: "T", G14: "M", G15: "LeftShift", G16: "A", G17: "S", G18: "D", G19: "F",
          G20: "LeftCtrl", G21: "C", G22: "Space", G23: "V", G24: "LeftAlt", G25: { mouse: "Middle" },
          STICK_UP: "W", STICK_DOWN: "S", STICK_LEFT: "A" },
        M2: { color: "#FFFFFF", G1: "LeftCtrl+C", G2: "LeftCtrl+V", G6: { macro: "Ctrl+S" }, G7: { wheel: 1 } },
        M3: { color: "#00FFFF", G2: { macro: "autoclick-toggle" } },
      },
      macros: {
        "Ctrl+S": { mode: "once", steps: ["down LeftCtrl", "down S", "wait 30", "up S", "up LeftCtrl", "wait 0"] },
        "autoclick-toggle": { mode: "toggle", steps: ["mouse_down Left", "wait 20", "mouse_up Left", "wait 80"] },
      },
    },
    notepad: { name: "Notepad", rules: [{ exe: "notepad.exe" }], banks: { M1: { color: "#0000FF", G1: "F5" }, M2: {}, M3: {} }, macros: {} },
  };
  const q = new URLSearchParams(location.search);
  let settings = { autostart: false, start_minimized: true, close_to_tray: true, overlay_key: "G25", profiles_dir: "C:\\Users\\…\\g13d\\config\\profiles",
    language: q.get("lang") || "en", keyboard_layout: q.get("kb") };
  let lighting = { settings: { enabled:false, idle_minutes:10, devices:["g13","g915","mouse","microphone"] }, mode:"auto", idle_seconds:0, idle_supported:true, signal_requested:false, streaming:[], error:null, port:19738 };
  const listeners = [];
  const emit = (payload) => listeners.filter((l) => l.name === "g13").forEach((l) => l.cb({ payload }));
  let headset = q.has("nohs") ? { present: false, connected: false } : { present: true, connected: !q.has("hsoff"), name: "PRO X Wireless",
    battery: 70, voltage_mv: 3958, charging: true, sidetone: 0, sleep_minutes: 10,
    volume: 96, muted: false, eq_installed: q.has("eq"),
    eq_profiles: [{ name: "", apps: [], gains: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0] }, { name: "FPS games", apps: ["cs2.exe"], gains: [-4, -3, -2, -1, 0, 2, 4, 5, 3, 0] }],
    eq_active: 0, eq_default: 0, eq_pinned: null, audio_device: "Headset (2- Logitech PRO X Wireless Gaming Headset)",
    equalizer: { freqs: [32, 64, 125, 250, 500, 1000, 2000, 4000, 8000, 16000], gains: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0], min_db: -12, max_db: 12 } };
  let mouse = q.has("nomouse") ? { connected: false } : {
    connected: true, name: "G502 X PLUS", battery: 93, charging: true, profile: 2, current_dpi: 1200,
    dpi_min: 100, dpi_max: 25600, dpi_step: 50, ghub_running: q.has("ghub"), message: null, error: false,
    settings: { dpi: [800, 1200, 1600, 2400, 3200], default_slot: 2, shift_slot: 0, report_rate_hz: 500, lighting: { effect: "signature" },
      buttons: [{ mouse: "Left" }, { mouse: "Right" }, { mouse: "Middle" }, { mouse: "Back" }, { special: "gshift" }, { mouse: "Forward" },
        { special: "wheel_left" }, { special: "wheel_right" }, { special: "profile_cycle" }, { special: "dpi_up" }, { special: "dpi_down" },
        null, null, null, null, null],
      gshift: [{ mouse: "Left" }, { mouse: "Right" }, "LeftCtrl+T", { mouse: "Back" }, null, { mouse: "Forward" }, "LeftCtrl+LeftShift+Tab",
        "LeftCtrl+Tab", "LeftCtrl+0", "LeftCtrl+Z", "LeftCtrl+X", null, null, null, null, null] },
  };
  let keyboard = { connected: !q.has("nokb"), name: "G915", transport: "LIGHTSPEED", voltage_mv: 3998, regular_supported: true, regular_active: false,
    per_key_supported: true, get color_keys() { return [...ALL_CODES.filter(key => !/^F(1[3-9]|2[0-4])$/.test(key) && !["VolumeUp", "VolumeDown", "MediaStop"].includes(key)), "G1", "G2", "G3", "G4", "G5", "Logo", "Brightness"]; },
    lighting_supported: true, brightness_supported: true, gkeys_supported: true, bank: "M1", held: 0, revision: 0,
    settings: { enabled: false, color: null, brightness: null, regular_enabled: false, regular_keys: {}, per_key_enabled: false, key_colors: {},
      profile: { name: "G915", banks: { M1: {}, M2: {}, M3: {} }, macros: {} } } };
  let razer = { connected: !q.has("nonaga"), connection: "USB", settings: {enabled:false,brightness:100,colors:{4:"#00ff00",5:"#00ff00"},controls:{enabled:false,automatic:true,default_profile:"default",selected_profile:"default",plate:0,profiles:[{id:"default",name:"Default",apps:[],dpi:[400,800,1600,3200,6400],default_stage:2,shift_dpi:400,polling:null,buttons:{},macros:{}}]}}, lighting_active:false, synapse_running:false, revision:0, controls_revision:0, controls_active:false, side_plate:3, error:false };
  let pedal = {connected:q.has("fs22"),app_profile:"default",assignment:null,onboard:"B",error:null};
  let microphone = { present: !q.has("nomic"), connected: !q.has("nomic"), name: "Yeti GX", gain: q.has("nomic") ? null : 65,
    muted: q.has("nomic") ? null : false, smart_lock: q.has("nomic") ? null : false, zones: q.has("nomic") ? [] : [{ id: 0, static_effect: 1 }, { id: 1, static_effect: 1 }],
    settings: { colors: null }, lighting_active: false, input_supported: true, input: q.has("nomic") ? null : { device: "Microphone (Yeti GX)", peak: 0.25, muted: false }, revision: 0, error: false };
  keyboard.app_profile=microphone.app_profile=razer.app_profile="default";
  function deviceSnapshot(){
    const {controls,...lighting}=razer.settings;
    return structuredClone({keyboard:keyboard.settings,yeti:microphone.settings,naga:lighting,pedal:pedal.assignment});
  }
  const baseline=deviceSnapshot(), slots=new Map();
  const catalog=()=>({controls:structuredClone(razer.settings.controls),active:razer.app_profile,revision:razer.controls_revision});
  const gameCatalog = window.__GNEXUS_TEST_CATALOG__ || [
    { id: "ghub-stock:wow", name: "World of Warcraft", source: "G HUB stock", notes: [],
      profile: { name: "World of Warcraft", rules: [{ exe: "Wow.exe" }], banks: { M1: {}, M2: {}, M3: {} }, macros: {} },
      commands: [
        { id: "1", name: "Hot Bar Slot 1", category: "Interface", action: { command: "Hot Bar Slot 1", keys: "1" }, sequence: null, bindings: [], unavailable: null },
        { id: "2", name: "Pet Attack", category: "Pet", action: { command: "Pet Attack", keys: "RightCtrl+1" }, sequence: null, bindings: [], unavailable: null },
        { id: "3", name: "Unsupported integration", category: "Integration", action: null, sequence: null, bindings: [], unavailable: "Requires G HUB integration" },
      ] },
    { id: "ghub-personal:wow", name: "World of Warcraft · WOW", source: "G HUB personal", notes: ["Choose which G13 controls receive these commands."],
      profile: { name: "World of Warcraft · WOW", rules: [{ exe: "Wow.exe" }], banks: { M1: {}, M2: {}, M3: {} }, macros: {} },
      commands: [{ id: "c1", name: "C1", category: "My commands", action: { macro: "C1" },
        sequence: { mode: "once", steps: ["down LeftCtrl", "wait 50", "down 1", "wait 50", "up 1", "up LeftCtrl"] }, bindings: ["g915_g1_m2"], unavailable: null }] },
    { id: "lgs-personal:warlock", name: "WORLOCK2", source: "LGS personal", notes: [],
      profile: { name: "WORLOCK2", rules: [{ exe: "Wow.exe" }], banks: { M1: { G1: { command: "Hot Bar Slot 1", keys: "1" } }, M2: {}, M3: {} }, macros: {} },
      commands: [{ id: "slot1", name: "Hot Bar Slot 1", category: "Commands", action: { command: "Hot Bar Slot 1", keys: "1" }, sequence: null, bindings: ["M1 G1"], unavailable: null }] },
  ];
  const commands = {
    list_game_catalog: () => ({ warnings: [], entries: gameCatalog.map(g => ({ id: g.id, name: g.name, source: g.source, commands: g.commands.length, available: g.commands.filter(c => c.action).length, layout: Object.values(g.profile.banks).some(b => Object.keys(b).length) })) }),
    game_catalog_entry: ({ id }) => structuredClone(gameCatalog.find(g => g.id === id)),
    create_game_profile: ({ id }) => {
      const game = gameCatalog.find(g => g.id === id), profileId = "game-" + Object.keys(profiles).length;
      profiles[profileId] = structuredClone(game.profile);
      return { id: profileId, name: game.name, skipped: game.notes };
    },
    set_razer_lighting: ({ settings }) => {
      razer = {...razer, settings:{...structuredClone(settings),controls:razer.settings.controls}, lighting_active:settings.enabled, revision:razer.revision+1, message:"Naga lighting saved"};
      setTimeout(()=>emit({type:"razer",status:structuredClone(razer)}),30);
    },
    save_footswitch: ({appProfile,assignment}) => {
      if (!pedal.connected || pedal.app_profile !== appProfile) throw "Return to the app profile you were editing";
      pedal = {...pedal,assignment,onboard:assignment?.sequence ? `Key sequence (${assignment.sequence.length} keys)` : actionLabel(assignment?.keys || assignment) || "B"};
      emit({type:"pedal",status:structuredClone(pedal)});
      return structuredClone(pedal);
    },
    get_app_profiles:catalog,
    save_app_profiles: ({controls,copies,revision}) => {
      if(revision!==razer.controls_revision)throw "App profiles changed. Discard edits and try again.";
      slots.set(razer.app_profile,deviceSnapshot());
      for(const [id,source] of Object.entries(copies||{}))if(!slots.has(id))slots.set(id,structuredClone(slots.get(source)||baseline));
      const p=controls.profiles.find(p=>p.id===(controls.automatic?controls.default_profile:controls.selected_profile));
      if(p.id!==razer.app_profile){
        const saved=structuredClone(slots.get(p.id)||baseline);
        keyboard={...keyboard,settings:saved.keyboard,app_profile:p.id,bank:saved.keyboard.active_bank||"M1"};
        microphone={...microphone,settings:saved.yeti,app_profile:p.id};
        razer.settings={...razer.settings,...saved.naga};
        pedal={...pedal,app_profile:p.id,assignment:saved.pedal,onboard:saved.pedal?.sequence ? `Key sequence (${saved.pedal.sequence.length} keys)` : actionLabel(saved.pedal?.keys || saved.pedal) || "B"};
        emit({type:"pedal",status:structuredClone(pedal)});
        emit({type:"keyboard",status:structuredClone(keyboard)});
        emit({type:"microphone",status:structuredClone(microphone)});
      }
      razer={...razer,app_profile:p.id,settings:{...razer.settings,controls:structuredClone(controls)},controls_revision:razer.controls_revision+1,
        controls_error:null,controls_active:controls.enabled,active_profile:controls.enabled?p.name:null,dpi:controls.enabled?p.dpi[p.default_stage]:null,side_plate:controls.plate||3};
      emit({type:"razer",status:structuredClone(razer)});
      emit({type:"app_profiles"});
      return catalog();
    },
    set_microphone_control: ({ control, value }) => {
      if (!microphone.connected) throw "Yeti GX is not connected";
      if (control === "gain") microphone.gain = value;
      if (control === "mute") microphone.muted = !!value;
      if (control === "smart_lock") microphone.smart_lock = !!value;
      microphone = { ...microphone, revision: microphone.revision + 1, message: "Yeti GX settings applied" };
      setTimeout(() => emit({ type: "microphone", status: structuredClone(microphone) }), 30);
    },
    set_microphone_lighting: ({ settings }) => {
      microphone = { ...microphone, settings: structuredClone(settings), lighting_active: settings.colors != null, revision: microphone.revision + 1, message: "Yeti GX settings applied" };
      setTimeout(() => emit({ type: "microphone", status: structuredClone(microphone) }), 30);
    },
    apply_keyboard: ({ settings }) => {
      keyboard = { ...keyboard, bank: settings.active_bank || "M1", settings: structuredClone(settings), regular_active: !!settings.regular_enabled && Object.keys(settings.regular_keys || {}).length > 0, message: "G915 settings saved", revision: keyboard.revision + 1 };
      setTimeout(() => emit({ type: "keyboard", status: keyboard }), 50);
    },
    switch_keyboard_bank: ({ bank }) => {
      keyboard = { ...keyboard, bank, settings: { ...keyboard.settings, active_bank: bank }, revision: keyboard.revision + 1, message: `G915 profile ${bank} active` };
      const active = keyboard.settings.banks?.[bank] || keyboard.settings;
      keyboard.regular_active = !!active.regular_enabled && Object.keys(active.regular_keys || {}).length > 0;
      setTimeout(() => emit({ type: "keyboard", status: keyboard }), 20);
    },
    pause_regular_keys: () => {
      keyboard = { ...keyboard, regular_active: false, message: "Regular-key assignments paused. Apply to resume." };
      setTimeout(() => emit({ type: "keyboard", status: keyboard }), 20);
    },
    get_status: () => ({ keyboard, microphone, razer, pedal, connected: !q.has("nog13") && !location.hash.includes("offline"), bank: "M1", active_profile: "demo", recording: false, display_on: true, dry_run: true, error: null }),
    list_profiles: () => Object.entries(profiles).map(([id, p], i) => ({ id, number: i + 1, name: p.name, default: !!p.default, apps: p.rules.map((r) => r.exe || r.title), error: null })),
    set_preview: () => {},
    set_pinned: () => {},
    record_start: () => console.log("[mock] record"),
    record_status: () => q.has("norecord") ? 0 : 4,
    record_stop: () => q.has("norecord") ? [] : ["down LeftCtrl", "wait 82", "down C", "wait 64", "up C", "wait 40", "up LeftCtrl", "wait 300", "mouse_down Right", "wait 120", "mouse_up Right"],
    detected_apps: () => ({
      running: [{ exe: "Notepad.exe", title: "Untitled – Notepad" }, { exe: "zen.exe", title: "Twitch — Zen Browser" }],
      recent: [{ exe: "wardogs.exe", title: "WARDOGS" }],
    }),
    assign_game: ({ id, exe }) => { profiles[id].rules.push({ exe }); },
    load_profile: ({ id }) => structuredClone(profiles[id]),
    save_profile: ({ id, profile, assignedKeys = [] }) => {
      const key = settings.overlay_key;
      const claimed = key && ["M1", "M2", "M3"].some(bank => profile.banks?.[bank]?.[key] != null &&
        (assignedKeys.includes(key) || JSON.stringify(profile.banks[bank][key]) !== JSON.stringify(profiles[id]?.banks?.[bank]?.[key])));
      if (claimed) settings.overlay_key = null;
      if (profile.default) for (const p of Object.values(profiles)) p.default = false;
      profiles[id] = structuredClone(profile);
      console.log("[mock] saved", id, profile);
      return claimed ? key : null;
    },
    create_profile: ({ name, from }) => {
      const id = name.toLowerCase().replace(/[^a-z0-9]+/g, "-");
      profiles[id] = from ? { ...structuredClone(profiles[from]), name, default: false, rules: [] } : { name, rules: [], banks: { M1: {}, M2: {}, M3: {} }, macros: {} };
      return id;
    },
    delete_profile: ({ id }) => { delete profiles[id]; },
    get_lighting: () => ({...structuredClone(lighting),signal_requested:lighting.settings.enabled && (lighting.mode==="signalrgb" ||
      (lighting.mode==="auto" && lighting.idle_seconds>=lighting.settings.idle_minutes*60))}),
    install_stream_deck_action: () => {},
    set_lighting: ({settings}) => { if (settings.idle_minutes < 1 || settings.idle_minutes > 240) throw "Idle timeout must be between 1 and 240 minutes"; lighting.settings = structuredClone(settings); if (!settings.enabled) lighting.mode = "auto"; },
    select_lighting: ({mode}) => { if (mode === "signalrgb" && !lighting.settings.enabled) throw "Enable the SignalRGB bridge in Settings first"; lighting.mode = mode; },
    get_settings: () => settings,
    color_palette: () => JSON.parse(localStorage.getItem("gnexus-test-colors") || "[]"),
    save_color_swatch: ({color, remove}) => {
      let colors = JSON.parse(localStorage.getItem("gnexus-test-colors") || "[]");
      color = color.toUpperCase();
      if (remove) colors = colors.filter(c => c !== color);
      else if (!colors.includes(color)) colors.push(color);
      localStorage.setItem("gnexus-test-colors", JSON.stringify(colors));
      return colors;
    },
    set_settings: (a) => { settings = { ...settings, autostart: a.autostart, start_minimized: a.startMinimized, close_to_tray: a.closeToTray, overlay_key: a.overlayKey, overlay_position: a.overlayPosition, auto_backup: a.autoBackup, auto_backup_keep: a.autoBackupKeep }; },
    backup_now: () => (settings.last_backup = "2026-10-17 15:30"),
    close_overlay: () => {},
    open_profiles_dir: () => {},
    app_version: () => "1.5.3-2",
    check_update: () => new URLSearchParams(location.search).get("update"),
    install_update: () => {},
    open_link: ({ which }) => { console.log("open_link", which); },
    key_names: () => { throw "not available in the mock"; },
    gamepad_status: () => null,
    set_language: ({ language, keyboardLayout }) => {
      const u = new URL(location.href);
      u.searchParams.set("lang", language || ""); u.searchParams.set("kb", keyboardLayout || "");
      location.href = u.toString();
    },
    export_config: () => "C:\\Users\\…\\G Nexus.g13backup",
    import_config: () => 2,
    reset_config: () => {},
    open_backups_dir: () => {},
    ui_language: () => {},
    get_headset: () => structuredClone(headset),
    set_headset_sidetone: ({ level }) => { headset = { ...headset, sidetone: level }; emit({ type: "headset", status: structuredClone(headset) }); },
    save_eq_profile: ({ index, profile }) => {
      const list = headset.eq_profiles.slice();
      let i = index;
      if (i == null) { list.push(profile); i = list.length - 1; } else list[i] = profile;
      headset = { ...headset, eq_profiles: list, eq_active: i, equalizer: { ...headset.equalizer, gains: profile.gains } };
      emit({ type: "headset", status: structuredClone(headset) });
    },
    delete_eq_profile: ({ index }) => { const list = headset.eq_profiles.filter((_, i) => i !== index); headset = { ...headset, eq_profiles: list, eq_active: headset.eq_default }; emit({ type: "headset", status: structuredClone(headset) }); },
    use_eq_profile: ({ index }) => { headset = { ...headset, eq_active: index }; emit({ type: "headset", status: structuredClone(headset) }); },
    set_eq_default: ({ index }) => { headset = { ...headset, eq_default: index }; emit({ type: "headset", status: structuredClone(headset) }); },
    pin_eq_profile: ({ index }) => { headset = { ...headset, eq_pinned: index, eq_active: index ?? headset.eq_default }; emit({ type: "headset", status: structuredClone(headset) }); },
    audio_eq_install: () => { headset = { ...headset, eq_installed: true }; emit({ type: "headset", status: structuredClone(headset) }); },
    audio_eq_uninstall: () => { headset = { ...headset, eq_installed: false }; emit({ type: "headset", status: structuredClone(headset) }); },
    set_headset_volume: ({ volume }) => { headset = { ...headset, volume }; emit({ type: "headset", status: structuredClone(headset) }); },
    set_headset_mute: ({ mute }) => { headset = { ...headset, muted: mute }; emit({ type: "headset", status: structuredClone(headset) }); },
    set_headset_sleep: ({ minutes }) => { headset = { ...headset, sleep_minutes: minutes }; emit({ type: "headset", status: structuredClone(headset) }); },
    set_headset_eq: ({ gains }) => { headset = { ...headset, equalizer: { ...headset.equalizer, gains } }; emit({ type: "headset", status: structuredClone(headset) }); },
    get_mouse: () => structuredClone(mouse),
    preview_mouse: (a) => console.log("[mock] preview", a),
    export_mouse_profile: () => "C:\\Users\\…\\G502 X PLUS.g13mouse",
    import_mouse_profile: () => null,
    select_mouse_profile: ({ sector }) => { mouse = { ...mouse, profile: sector, settings: structuredClone(mouse.profiles.find((p) => p.sector === sector).settings) }; emit({ type: "mouse", status: structuredClone(mouse) }); },
    enable_mouse_profile: ({ sector, enabled }) => { mouse.profiles.find((p) => p.sector === sector).enabled = enabled; emit({ type: "mouse", status: structuredClone(mouse) }); },
    revert_mouse: () => console.log("[mock] revert"),
    set_mouse_soft_default: ({ index }) => { mouse = { ...mouse, soft_default: index }; emit({ type: "mouse", status: structuredClone(mouse) }); },
    pin_mouse_soft: ({ index }) => { mouse = { ...mouse, soft_pinned: index, soft_active: index ?? mouse.soft_default ?? 0 }; emit({ type: "mouse", status: structuredClone(mouse) }); },
    macro_library: () => ({ "reload-fast": { mode: "once", steps: ["down R", "wait 20", "up R"] }, "click-spam": { mode: "repeat_while_held", steps: ["mouse_down Left", "wait 30", "mouse_up Left", "wait 60"] } }),
    save_library_macro: (a) => console.log("[mock] library +", a.name),
    delete_library_macro: (a) => console.log("[mock] library -", a.name),
    set_mouse_host: ({ on }) => {
      if (on && !mouse.soft_profiles.length) mouse.soft_profiles = [{ name: "", apps: [], settings: structuredClone(mouse.settings) }];
      mouse = { ...mouse, host: on, soft_active: on ? 0 : null, message: on ? "Temps réel : G Nexus pilote la souris" : "Profils intégrés de la souris réactivés", error: false };
      if (on) mouse.settings = structuredClone(mouse.soft_profiles[0].settings);
      emit({ type: "mouse", status: structuredClone(mouse) });
    },
    save_mouse_soft: ({ index, profile }) => {
      if (index == null) mouse.soft_profiles.push(profile); else mouse.soft_profiles[index] = profile;
      mouse = { ...mouse, message: "Profil enregistré", error: false };
      emit({ type: "mouse", status: structuredClone(mouse) });
    },
    delete_mouse_soft: ({ index }) => {
      mouse.soft_profiles.splice(index, 1);
      emit({ type: "mouse", status: structuredClone(mouse) });
    },
    apply_mouse: ({ settings }) => {
      setTimeout(() => {
        mouse = { ...mouse, settings: structuredClone(settings), message: "Enregistré dans la souris (profil 2)", error: false };
        emit({ type: "mouse", status: structuredClone(mouse) });
      }, 600);
    },
  };
  mouse.host = q.has("host");
  mouse.soft_profiles = mouse.connected ? [{ name: "", apps: [], settings: structuredClone(mouse.settings) }, { name: "", apps: ["eldenring.exe"], settings: { ...structuredClone(mouse.settings), dpi: [400, 800] , default_slot: 0, shift_slot: 0 } }] : [];
  mouse.soft_active = mouse.host ? 0 : null;
  if (mouse.connected) mouse.profiles = [1, 2, 3, 4, 5].map((n) => ({ sector: n, enabled: n <= 2, settings: { ...structuredClone(mouse.settings), report_rate_hz: n === 2 ? 500 : 1000 } }));
  window.__TAURI__ = {
    core: { invoke: async (cmd, args = {}) => { if (!commands[cmd]) throw "unknown command " + cmd; return commands[cmd](args); } },
    event: { listen: async (name, cb) => { listeners.push({ name, cb }); return () => {}; } },
  };
  // simulate a key press from the console: g13mock.press("G5")
  window.g13mock = {
    press(key, ms = 300) {
      emit({ type: "key", key, pressed: true });
      setTimeout(() => emit({ type: "key", key, pressed: false }), ms);
    },
  };
})();
