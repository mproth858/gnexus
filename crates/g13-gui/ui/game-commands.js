// Local Logitech command library. Game data comes from the installed catalogs;
// chosen actions are copied into the target profile and work without Logitech.
"use strict";
const GameCommands = {
  summary: null, entries: new Map(), pending: null, active: null, generation: 0,
  selected: null, source: "", gameQuery: "", commandQuery: "", error: "", busy: false,

  async ensure(refresh = false) {
    if (this.pending) return this.pending;
    if (this.summary && !refresh) return;
    this.busy = true; this.error = "";
    if (refresh) this.generation++;
    this.pending = (async () => {
      try {
        const result = await invoke("list_game_catalog", { refresh });
        this.summary = result;
        if (refresh) this.entries.clear();
        if (!result.entries.some(g => g.id === this.selected)) {
          this.selected = (result.entries.find(g => g.name === S.dto?.name) ||
            result.entries.find(g => g.name === "World of Warcraft" && g.source === "G HUB stock") || result.entries[0])?.id;
        }
      } catch (e) { this.error = String(e); }
      finally { this.busy = false; this.pending = null; }
    })();
    return this.pending;
  },

  applicationNames(game) {
    const seen=new Set();
    return (game.profile?.rules || []).filter(r=>r.exe && !r.title).map(r=>String(r.exe).trim().replace(/^"|"$/g,"").split(/[\\/]/).pop())
      .filter(name=>name && !seen.has(name.toLowerCase()) && seen.add(name.toLowerCase()));
  },

  mount(root, browse, options = {}) {
    this.active = root;
    const preferredId=options.preferredId || (!browse && S.pick?.gameCatalogId);
    if(preferredId){this.selected=preferredId;this.source="";this.gameQuery="";this.commandQuery="";}
    root.classList.add("game-browser-host");
    root.dataset.browse = String(browse);
    root.dataset.device=options.device || "g13";
    delete root.dataset.missingGame;
    root.innerHTML = `<div class="game-catalog-tools">
      <label>Source<select data-game-source aria-label="Command source"><option value="">All sources</option></select></label>
      <button class="ghost small" data-game-refresh>Refresh from Logitech</button>
      <span data-game-count class="muted"></span>
    </div><div data-game-status class="game-catalog-status" role="status"></div>
    <div class="game-catalog-columns">
      <div class="game-catalog-games"><label class="sr-only" for="${browse ? "library" : "picker"}-game-search">Find a game or profile</label>
        <input id="${browse ? "library" : "picker"}-game-search" data-game-search placeholder="Find a game or profile…" autocomplete="off">
        <div data-game-list class="game-list" aria-label="Games and profiles"></div></div>
      <div class="game-catalog-detail"><div data-game-heading></div>
        <input data-command-search aria-label="Find a command" placeholder="Find a command by name or key…" autocomplete="off">
        <div data-command-list class="game-command-list"></div>
        <div data-game-footer class="game-catalog-footer"></div></div>
    </div>`;
    root.querySelector("[data-game-search]").value = this.gameQuery;
    root.querySelector("[data-command-search]").value = this.commandQuery;
    root.querySelector("[data-game-search]").addEventListener("input", e => { this.gameQuery = e.target.value; this.paintGames(root); });
    root.querySelector("[data-command-search]").addEventListener("input", e => { this.commandQuery = e.target.value; this.paintCommands(root); });
    root.querySelector("[data-game-source]").addEventListener("change", e => { this.source = e.target.value; this.paintGames(root); });
    root.querySelector("[data-game-refresh]").addEventListener("click", async () => {
      const wanted=this.selected || preferredId;
      const pending = this.ensure(true); this.paint(root); await pending;
      if (this.active === root) {
        if(wanted){
          this.selected=this.summary?.entries.some(g=>g.id===wanted)?wanted:null;
          if(this.selected)delete root.dataset.missingGame;else root.dataset.missingGame="true";
        }
        this.paint(root); await this.loadSelected(root);
      }
    });
    root.querySelector("[data-game-list]").addEventListener("click", e => {
      const button = e.target.closest("[data-game-id]");
      if (!button) return;
      this.selected = button.dataset.gameId; this.commandQuery = "";
      delete root.dataset.missingGame;
      root.querySelector("[data-command-search]").value = "";
      this.paint(root); this.loadSelected(root);
    });
    root.querySelector("[data-command-list]").addEventListener("click", e => {
      const button = e.target.closest("[data-game-command]");
      if (button && !button.disabled && !browse) this.choose(+button.dataset.gameCommand);
    });
    root.querySelector("[data-game-footer]").addEventListener("click", async e => {
      if (!e.target.closest("[data-create-game]")) return;
      const button = e.target.closest("button"); button.disabled = true;
      try {
        if(options.createProfile){
          const game=this.entries.get(this.selected);
          if(!game)throw new Error("Choose a game first");
          const result=await options.createProfile(game);
          openSheet("#app-profiles");toast(`${result.existing?"Opened":"Created"} “${result.name}”.`);
          return;
        }
        const result = await invoke("create_game_profile", { id: this.selected });
        closeSheets(); await refreshProfiles(); await loadEdit(result.id);
        if (result.skipped.length) showReport("GAME PROFILE", `Created “${result.name}”.`, result.skipped);
        else toast(`Created “${result.name}”`);
      } catch (err) { toast(String(err), true); button.disabled = false; }
    });
    this.paint(root);
    this.ensure().then(async () => {
      if (this.active === root) {
        if(preferredId && !this.summary?.entries.some(g=>g.id===preferredId)){this.selected=null;root.dataset.missingGame="true";}
        this.paint(root);await this.loadSelected(root);
      }
    });
  },

  paint(root) {
    if (this.active !== root || !root.querySelector("[data-game-source]")) return;
    const sources = [...new Set((this.summary?.entries || []).map(g => g.source))].sort();
    const select = root.querySelector("[data-game-source]");
    select.innerHTML = '<option value="">All sources</option>' + sources.map(s => `<option value="${esc(s)}">${esc(s)}</option>`).join("");
    select.value = this.source;
    root.querySelector("[data-game-refresh]").disabled = this.busy;
    const warnings = this.summary?.warnings || [];
    root.querySelector("[data-game-status]").innerHTML = this.error ? `<p class="game-error">${esc(this.error)} — use Refresh to retry.</p>` : this.busy ? "Reading Logitech profiles…" :
      root.dataset.missingGame?"This game is missing from the library. Choose a game below or refresh the sources.":
      warnings.length ? `<details><summary>${warnings.length} source notice${warnings.length === 1 ? "" : "s"}</summary>${warnings.map(w => `<p>${esc(w)}</p>`).join("")}</details>` : "";
    this.paintGames(root); this.paintCommands(root);
  },

  paintGames(root) {
    const all = this.summary?.entries || [];
    const query = this.gameQuery.trim().toLowerCase();
    const list = all.filter(g => (!this.source || g.source === this.source) && `${g.name} ${g.source}`.toLowerCase().includes(query));
    root.querySelector("[data-game-count]").textContent = `${all.length.toLocaleString()} profiles`;
    root.querySelector("[data-game-list]").innerHTML = list.map(g => `<button class="game-profile-row${this.selected === g.id ? " selected" : ""}" data-game-id="${esc(g.id)}" aria-pressed="${this.selected === g.id}">
      <strong>${esc(g.name)}</strong><span>${esc(g.source)} · ${g.available}/${g.commands} commands</span></button>`).join("") ||
      `<p class="muted">${this.busy || !this.summary ? "Loading profiles…" : all.length ? "No matching games or profiles." : "No catalogs found. Install Logitech Gaming Software or G HUB, then refresh."}</p>`;
  },

  async loadSelected(root) {
    const id = this.selected;
    const generation = this.generation;
    this.paintCommands(root);
    if (!id || this.entries.has(id)) return;
    try {
      const game = await invoke("game_catalog_entry", { id });
      if (generation !== this.generation) return;
      this.entries.set(id, game);
      if (this.active === root && this.selected === id) this.paintCommands(root);
    } catch (e) {
      if (this.active === root && this.selected === id) root.querySelector("[data-command-list]").textContent = `Could not load commands: ${e}`;
    }
  },

  reason(c) {
    if (!c.action) return c.unavailable || "Unsupported command";
    if (S.pick?.device === "pedal") {
      if (c.sequence || !c.action.keys) return "Choose a keyboard command for the pedal";
      if (c.action.keys.split("+").filter(k => !MODIFIERS.includes(canonicalKey(k))).length > 1)
        return "The pedal supports one key plus modifiers";
    }
    if (S.pick?.mouse && !S.pick.macros && c.sequence) return "Requires software mode for macros";
    if (S.pick?.mouse && !S.pick.macros && c.action.keys) {
      const keys = c.action.keys.split("+");
      if (keys.filter(k => !MODIFIERS.includes(k)).length > 1) return "Mouse memory supports one key plus modifiers";
    }
    return "";
  },

  paintCommands(root) {
    const g = this.entries.get(this.selected);
    const summary = this.summary?.entries.find(g => g.id === this.selected);
    const browse = root.dataset.browse === "true";
    root.querySelector("[data-game-heading]").innerHTML = `<h3>${esc(g?.name || summary?.name || "Choose a game")}</h3><p class="muted">${esc(g?.source || "")} ${g ? "· " + g.commands.filter(c => c.action).length + " assignable commands" : ""}</p>`;
    root.querySelector("[data-game-footer]").innerHTML = g ? browse ? root.dataset.device==="naga"?
      `<p class="muted">Creates an app profile for all devices. The Naga starts with your current sensitivity settings and original button assignments. ${this.applicationNames(g).length?"Application names are copied for optional automatic profile switching.":"Add the game's executable in Applications to use automatic switching."}</p><button class="primary" data-create-game>Create app profile</button>`:
      `<p class="muted">${summary?.layout ? "Creates a new G13 profile using the saved G13 layout." : "Creates a new G13 profile with unassigned controls. Assign commands to your preferred keys."}</p><button class="primary" data-create-game>Create G13 profile</button>` : '<p class="muted">Choose a command to assign it. Stock mappings may differ from your in-game keybindings.</p>' : "";
    const list = root.querySelector("[data-command-list]");
    if (!g) { list.innerHTML = `<p class="muted">${this.selected ? "Loading commands…" : "Select a profile on the left."}</p>`; return; }
    const query = this.commandQuery.trim().toLowerCase();
    const cur = S.pick?.dance ? S.dance?.[S.danceSlot] : S.pick?.get?.();
    list.innerHTML = g.commands.map((c,i) => ({c,i})).filter(({c}) => `${c.name} ${c.category} ${c.action?.keys || ""} ${c.bindings.join(" ")}`.toLowerCase().includes(query)).map(({c,i}) => {
      const reason = browse ? c.unavailable || "" : this.reason(c);
      const mapping = c.sequence ? `${c.sequence.steps.length} steps · ${c.sequence.mode}` : c.action?.keys || (c.action ? actionLabel(c.action) : "Unavailable");
      return `<div class="game-command-row${!browse && sameAction(cur,c.action) ? " current" : ""}">
        <button type="button" data-game-command="${i}" ${reason || browse ? "disabled" : ""} title="${esc(reason || (browse ? "Open a key’s Game commands tab to assign" : "Assign " + c.name))}">
          <strong>${esc(c.name)}</strong><span class="game-command-keys">${esc(mapping)}</span><small>${esc(c.category)}${reason ? " · " + esc(reason) : ""}</small></button>
        ${c.bindings.length || c.sequence ? `<details><summary>${c.sequence ? "Sequence / " : ""}Original assignments</summary>${c.bindings.length ? `<p>${esc(c.bindings.join(" · "))}</p>` : ""}${c.sequence ? `<pre>${esc(c.sequence.steps.join("\n"))}</pre>` : ""}</details>` : ""}
      </div>`;
    }).join("") || '<p class="muted">No matching commands.</p>';
  },

  choose(index) {
    const game = this.entries.get(this.selected), c = game?.commands[index];
    if (!c || this.reason(c) || !S.pick) return;
    let action = structuredClone(c.action);
    if (c.sequence) {
      const macros = S.pick.macros ? S.pick.macros() : (S.dto.macros ||= {});
      const base = `${game.name} · ${c.name}`;
      let name = base, suffix = 2;
      while (macros[name] && JSON.stringify(macros[name]) !== JSON.stringify(c.sequence)) name = `${base} (${suffix++})`;
      macros[name] = structuredClone(c.sequence); action = { macro: name };
    } else if (S.pick.mouse && action.keys) { action = action.keys; }
    assign(action);
  },
};
$("#btn-game-profiles").addEventListener("click", () => {
  openSheet("#game-profiles"); GameCommands.mount($("#game-profile-browser"), true);
});
