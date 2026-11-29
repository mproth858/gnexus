// UI-only regression test; native hardware and user settings are not touched.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const http = require('node:http');
const {chromium} = require(require.resolve('playwright', {paths:[path.resolve('target/ui-test'), process.cwd()]}));

(async () => {
  const root = path.resolve('crates/g13-gui/ui');
  const server = http.createServer((req,res) => {
    const url = new URL(req.url,'http://localhost');
    const file = path.resolve(root, '.' + (url.pathname === '/' ? '/index.html' : decodeURIComponent(url.pathname)));
    if (!file.startsWith(root + path.sep)) {res.writeHead(403).end();return;}
    fs.readFile(file,(err,data) => {
      if (err) {res.writeHead(404).end();return;}
      res.setHeader('Content-Type',file.endsWith('.js')?'text/javascript':file.endsWith('.css')?'text/css':file.endsWith('.html')?'text/html':'application/octet-stream');res.end(data);
    });
  });
  await new Promise(resolve => server.listen(0,'127.0.0.1',resolve));
  const browser = await chromium.launch({channel:'msedge',headless:true});
  try {
    const page = await browser.newPage({viewport:{width:1180,height:900}});
    const errors=[];page.on('pageerror',e=>errors.push(e.message));
    await page.goto(`http://127.0.0.1:${server.address().port}/?lang=en&kb=us`);
    await page.waitForFunction(()=>S.dto && typeof GameCommands !== 'undefined');
    // A same-value reassignment still claims the overlay key. A subsequent edit
    // inside the debounce window must retain that claim in the saved request.
    await page.evaluate(()=>{openPicker('G25');assign({command:'Autorun',keys:'NumLock'});});
    await page.waitForFunction(()=>saveTimers.size===0);
    assert.equal(await page.evaluate(async()=>(await invoke('get_settings')).overlay_key),null);
    await page.waitForFunction(()=>document.querySelector('#toast').textContent.includes('Overlay shortcut cleared (G25)'));
    await page.evaluate(async()=>{
      await invoke('set_settings',{overlayKey:'G25'});
      openPicker('G25');assign({command:'Autorun',keys:'NumLock'});
      S.dto.name='Renamed before save';save();
    });
    await page.waitForFunction(()=>saveTimers.size===0);
    assert.equal(await page.evaluate(async()=>(await invoke('get_settings')).overlay_key),null);
    await page.evaluate(async()=>{
      await invoke('set_settings',{overlayKey:'G25'});
      S.dto.name='Unrelated rename';save();
    });
    await page.waitForFunction(()=>saveTimers.size===0);
    assert.equal(await page.evaluate(async()=>(await invoke('get_settings')).overlay_key),'G25');
    await page.evaluate(()=>openPicker('G1'));
    await page.locator('#picker-tabs [data-tab="games"]').click();
    await page.locator('#picker-body [data-command-search]').fill('Hot Bar Slot 1');
    await page.getByRole('button',{name:'Hot Bar Slot 1',exact:false}).filter({has:page.locator('strong')}).last().click();
    assert.deepEqual(await page.evaluate(()=>S.dto.banks.M1.G1),{command:'Hot Bar Slot 1',keys:'1'});
    await page.waitForFunction(()=>document.querySelector('#toast').textContent.includes('G1 → Hot Bar Slot 1'));
    assert.equal(await page.evaluate(async()=>(await invoke('load_profile',{id:S.editId})).banks.M1.G1.command),'Hot Bar Slot 1');
    await page.evaluate(async()=>{await loadEdit(S.editId);openPicker('G1');});
    assert.equal(await page.locator('#picker-current').innerText(),'Hot Bar Slot 1');
    await page.locator('#picker-body [data-game-source]').selectOption('G HUB personal');
    await page.locator('#picker-body [data-game-id="ghub-personal:wow"]').click();
    await page.locator('#picker-body [data-game-command="0"]').click();
    const macro=await page.evaluate(()=>({action:S.dto.banks.M1.G1,macros:S.dto.macros}));
    assert.equal(macro.action.macro,'World of Warcraft · WOW · C1');
    assert.deepEqual(macro.macros[macro.action.macro].steps,['down LeftCtrl','wait 50','down 1','wait 50','up 1','up LeftCtrl']);
    // Import collision: preserve the user's existing macro instead of overwriting.
    await page.evaluate(()=>{S.dto.macros['World of Warcraft · WOW · C1']={mode:'once',steps:['down X','up X']};openPicker('G2');});
    await page.locator('#picker-body [data-game-command="0"]').click();
    assert.equal(await page.evaluate(()=>S.dto.banks.M1.G2.macro),'World of Warcraft · WOW · C1 (2)');
    assert.deepEqual(await page.evaluate(()=>S.dto.macros['World of Warcraft · WOW · C1'].steps),['down X','up X']);
    const originalId=await page.evaluate(()=>S.editId);
    await page.locator('#btn-game-profiles').click();
    await page.locator('#game-profile-browser [data-game-source]').selectOption('LGS personal');
    await page.locator('#game-profile-browser [data-game-id="lgs-personal:warlock"]').click();
    await page.locator('[data-create-game]').click();
    await page.waitForFunction(()=>S.dto.name==='WORLOCK2');
    assert.deepEqual(await page.evaluate(()=>S.dto.banks.M1.G1),{command:'Hot Bar Slot 1',keys:'1'});
    await page.waitForFunction(()=>saveTimers.size===0);
    assert.equal(await page.evaluate(async id=>(await invoke('load_profile',{id})).banks.M1.G2.macro,originalId),'World of Warcraft · WOW · C1 (2)');
    // Unavailable commands are visible but cannot be assigned.
    await page.evaluate(()=>{openPicker('G3');});
    await page.locator('#picker-body [data-game-source]').selectOption('G HUB stock');
    await page.locator('#picker-body [data-game-id="ghub-stock:wow"]').click();
    assert.equal(await page.locator('#picker-body [data-game-command="2"]').isDisabled(),true);
    await page.locator('#picker-body [data-command-search]').fill('no such command');
    assert.match(await page.locator('#picker-body [data-command-list]').innerText(),/No matching commands/);
    await page.locator('#picker-body [data-command-search]').fill('');
    // A source failure leaves an explicit error and permits a retry.
    await page.evaluate(()=>{GameCommands.summary=null;GameCommands.error='Source temporarily unavailable';GameCommands.paint(GameCommands.active);});
    assert.match(await page.locator('#picker-body [data-game-status]').innerText(),/retry/);
    await page.locator('#picker-body [data-game-refresh]').click();
    await page.waitForFunction(()=>GameCommands.summary && !GameCommands.busy && !GameCommands.error);
    fs.mkdirSync('target/game-catalog-test',{recursive:true});
    await page.screenshot({path:'target/game-catalog-test/picker.png'});
    await page.setViewportSize({width:800,height:720});
    await page.screenshot({path:'target/game-catalog-test/picker-small.png'});
    const bounds=await page.locator('#picker').boundingBox();
    assert.ok(bounds.x>=0 && bounds.x+bounds.width<=801);
    assert.ok((await page.locator('#picker-body [data-command-list]').boundingBox()).height>100);
    assert.deepEqual(errors,[]);

    // Naga game templates use the same catalog, while keeping the G13 layout
    // separate. No live mouse or user's configuration is used by this test.
    await page.setViewportSize({width:1180,height:900});
    await page.evaluate(()=>closeSheets());
    await page.locator('#dev-tabs [data-dev="razer"]').click();
    await page.waitForFunction(()=>Razer.status?.connected);
    await page.locator('#naga-dpi input[type=number]').nth(2).fill('2400');
    await page.locator('#naga-dpi input[type=number]').nth(2).press('Tab');
    await page.locator('#naga-shift').fill('600');await page.locator('#naga-shift').press('Tab');
    await page.locator('#naga-polling').selectOption('500');
    await page.locator('#naga-buttons select[data-button="64"]').selectOption('dpi_shift');
    await page.locator('#naga-save').click();
    await page.waitForFunction(()=>!Razer.controlsSending && !Razer.controlsDirty);
    if(!await page.locator('#app-profiles').evaluate(e=>e.classList.contains('open')))await page.locator('#app-manage').click();
    await page.locator('#naga-games').click();
    await page.locator('#game-profile-browser [data-game-source]').selectOption('G HUB stock');
    await page.locator('#game-profile-browser [data-game-id="ghub-stock:wow"]').click();
    await page.waitForFunction(()=>GameCommands.entries.has('ghub-stock:wow'));
    await page.evaluate(()=>GameCommands.entries.get('ghub-stock:wow').profile.rules.push(
      {exe:'C:\\Games\\WOW.EXE'},{exe:'/games/Wow.exe'},{exe:'Wow-64.exe'},{title:'Game window'},{exe:'SharedLauncher.exe',title:'Specific game'}));
    assert.equal(await page.locator('[data-create-game]').innerText(),'Create app profile');
    await page.locator('[data-create-game]').click();
    await page.waitForFunction(()=>Razer.profile().game_catalog_id==='ghub-stock:wow');
    await page.locator('#app-profiles [data-close]').click();
    const nagaGame=await page.evaluate(()=>structuredClone(Razer.profile()));
    assert.equal(nagaGame.name,'World of Warcraft');
    assert.deepEqual(nagaGame.apps,['Wow.exe','Wow-64.exe']);
    assert.equal(nagaGame.dpi[2],2400);assert.equal(nagaGame.default_stage,2);
    assert.equal(nagaGame.shift_dpi,600);assert.equal(nagaGame.polling,500);
    assert.deepEqual(nagaGame.buttons,{});assert.deepEqual(nagaGame.macros,{});
    assert.equal(await page.evaluate(()=>Razer.controls.profiles[0].buttons[64].special),'dpi_shift');
    assert.equal(await page.evaluate(async()=>(await invoke('get_status')).razer.settings.controls.profiles.length),1,
      'creating a template prepares a draft instead of writing device settings');
    await page.locator('#naga-map-keys [data-map-key="64"]').click();
    await page.locator('#naga-pick').click();
    assert.equal(await page.evaluate(()=>S.pickerTab),'games');
    await page.waitForFunction(()=>GameCommands.selected==='ghub-stock:wow');
    assert.equal(await page.locator('#picker-body [data-game-search]').inputValue(),'');
    assert.equal(await page.locator('#picker-body [data-command-search]').inputValue(),'');
    await page.locator('#picker-body [data-game-command="1"]').click();
    assert.deepEqual(await page.evaluate(()=>Razer.profile().buttons[64]),{command:'Pet Attack',keys:'RightCtrl+1'});
    assert.equal(await page.evaluate(()=>Object.keys(Razer.profile().macros).length),0);
    // Existing recorded commands are copied automatically into the Naga profile.
    await page.locator('#naga-map-keys [data-map-key="65"]').click();
    await page.locator('#naga-pick').click();
    await page.locator('#picker-body [data-game-source]').selectOption('G HUB personal');
    await page.locator('#picker-body [data-game-id="ghub-personal:wow"]').click();
    await page.locator('#picker-body [data-game-command="0"]').click();
    const nagaSequence=await page.evaluate(()=>({action:Razer.profile().buttons[65],macros:Razer.profile().macros}));
    assert.deepEqual(nagaSequence.macros[nagaSequence.action.macro].steps,macro.macros[macro.action.macro].steps);
    await page.locator('#naga-save').click();
    await page.waitForFunction(()=>!Razer.controlsSending && !Razer.controlsDirty);
    const savedNaga=await page.evaluate(async()=>(await invoke('get_status')).razer.settings.controls.profiles.find(p=>p.game_catalog_id==='ghub-stock:wow'));
    assert.equal(savedNaga.buttons[64].command,'Pet Attack');
    assert.deepEqual(savedNaga.macros[nagaSequence.action.macro].steps,nagaSequence.macros[nagaSequence.action.macro].steps);
    // Reopening a game reuses its existing Naga profile and restores its context.
    if(!await page.locator('#app-profiles').evaluate(e=>e.classList.contains('open')))await page.locator('#app-manage').click();
    await page.locator('#naga-games').click();
    await page.waitForFunction(()=>GameCommands.selected==='ghub-stock:wow');
    await page.locator('[data-create-game]').click();
    assert.equal(await page.evaluate(()=>Razer.controls.profiles.length),2);
    assert.equal(await page.evaluate(()=>Razer.profile().buttons[64].command),'Pet Attack');
    await page.locator('#app-profiles [data-close]').click();
    // A removed library entry must not silently select a different game's commands.
    await page.evaluate(()=>{Razer.profile().game_catalog_id='removed-source';Razer.pickButton(66);});
    await page.waitForFunction(()=>GameCommands.selected===null);
    assert.match(await page.locator('#picker-body [data-game-status]').innerText(),/missing from the library/);
    await page.locator('#picker-body [data-game-refresh]').click();
    await page.waitForFunction(()=>!GameCommands.busy && GameCommands.selected===null);
    assert.equal(await page.locator('#picker-body [data-game-command]').count(),0);
    await page.evaluate(()=>{closeSheets();Razer.profile().game_catalog_id='ghub-stock:wow';
      while(Razer.controls.profiles.length<32){const p=Razer.profileDefault();p.id='extra-'+Razer.controls.profiles.length;p.name=p.id;Razer.controls.profiles.push(p);}Razer.renderControls();});
    if(!await page.locator('#app-profiles').evaluate(e=>e.classList.contains('open')))await page.locator('#app-manage').click();
    await page.locator('#naga-games').click();
    await page.locator('[data-create-game]').click();
    assert.equal(await page.evaluate(()=>Razer.controls.profiles.length),32,'existing game remains accessible at the profile limit');
    if(!await page.locator('#app-profiles').evaluate(e=>e.classList.contains('open')))await page.locator('#app-manage').click();
    await page.locator('#naga-games').click();
    await page.locator('#game-profile-browser [data-game-source]').selectOption('G HUB personal');
    await page.locator('#game-profile-browser [data-game-id="ghub-personal:wow"]').click();
    await page.locator('[data-create-game]').click();
    await page.waitForFunction(()=>document.querySelector('#toast').textContent.includes('32 app profiles'));
    assert.equal(await page.evaluate(()=>Razer.controls.profiles.length),32);
    assert.equal(await page.locator('[data-create-game]').isEnabled(),true);
    await page.setViewportSize({width:800,height:720});
    await page.screenshot({path:'target/game-catalog-test/naga-profiles-small.png'});
    const nagaBounds=await page.locator('#game-profiles').boundingBox();
    assert.ok(nagaBounds.x>=0 && nagaBounds.x+nagaBounds.width<=801);
    assert.deepEqual(errors,[]);

    // Optional end-to-end view of the real sanitized Rust parser output.
    const realFile='target/game-catalog-test/game-commands.json';
    if (fs.existsSync(realFile)) {
      const catalog=JSON.parse(fs.readFileSync(realFile,'utf8'));
      const real=await browser.newPage({viewport:{width:1180,height:900}});
      await real.addInitScript(entries=>{window.__GNEXUS_TEST_CATALOG__=entries;},catalog.entries);
      await real.goto(`http://127.0.0.1:${server.address().port}/?lang=en&kb=us`);
      await real.waitForFunction(()=>S.dto && typeof GameCommands !== 'undefined');
      await real.evaluate(()=>openPicker('G1'));
      await real.locator('#picker-tabs [data-tab="games"]').click();
      await real.locator('#picker-body [data-game-search]').fill('World of Warcraft');
      await real.waitForFunction(()=>GameCommands.entries.has(GameCommands.selected));
      await real.screenshot({path:'target/game-catalog-test/real-catalog.png'});
      assert.equal(await real.evaluate(()=>GameCommands.summary.entries.length),catalog.entries.length);
      await real.close();
    }
    console.log('Game command picker: keyboard/Naga assignments, persisted labels, sequences, game templates, profile context/limits, unavailable commands, retry and layout passed.');
  } finally { await browser.close(); await new Promise(resolve=>server.close(resolve)); }
})().catch(e=>{console.error(e);process.exitCode=1;});
