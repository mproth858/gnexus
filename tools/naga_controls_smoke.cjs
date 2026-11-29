// UI-only integration checks. Uses dev-mock; never opens a mouse HID handle.
const assert=require('node:assert/strict');
const {chromium}=require('playwright');
(async()=>{
  // Reproduce leaving an editor while native capture startup is still pending.
  const vm=require('node:vm'),fs=require('node:fs');let startCapture,stops=0;
  const context=vm.createContext({invoke:cmd=>cmd==='record_start'?new Promise(r=>startCapture=r):(stops++,Promise.resolve([])),clearInterval,structuredClone,
    toast:()=>{},t:x=>x});
  vm.runInContext(fs.readFileSync('crates/g13-gui/ui/macro-editor.js','utf8')+';globalThis.Editor=MacroEditor;',context);
  const fake={addEventListener(){}};const editor=new context.Editor({list:fake,edit:fake,get:()=>({combo:{steps:[]}})});editor.render=()=>{};editor.sel='combo';
  const pending=editor.toggleRecord();editor.abort();startCapture();await pending;
  assert.equal(editor.recording,false);assert.equal(editor.recordBusy,false);assert.equal(editor.recordTarget,null);assert.ok(stops>=1);
  const browser=await chromium.launch({channel:'msedge',headless:true});
  try {
    const page=await browser.newPage({viewport:{width:1180,height:900}});
    page.setDefaultTimeout(10000);
    const errors=[];page.on('pageerror',e=>errors.push(e.message));
    await page.goto('http://127.0.0.1:8765/?lang=en&kb=us');
    await page.waitForFunction(()=>Razer.status?.connected);
    await page.locator('#dev-tabs [data-dev="razer"]').click();
    const manage=()=>page.locator('#app-manage').click();
    const closeManager=()=>page.locator('#app-profiles [data-close]').click();
    const key=id=>page.locator(`#naga-map-keys [data-map-key="${id}"]`);
    const surface=name=>page.locator(`#naga-buttons [data-surface="${name}"]`).click();
    async function checkPlate(rows,first) {
      const drawn=await page.locator('#naga-map-keys button').evaluateAll(buttons=>{
        const byY=new Map();
        for(const b of buttons){
          const {x,y}=b.getBoundingClientRect();
          if(!byY.has(y))byY.set(y,[]);
          byY.get(y).push({x,number:Number(b.querySelector('span').textContent),id:Number(b.dataset.mapKey)});
        }
        return [...byY.entries()].sort(([a],[b])=>a-b).map(([,r])=>r.sort((a,b)=>a.x-b.x).map(k=>[k.number,k.id]));
      });
      assert.deepEqual(drawn,rows.map(row=>row.map(n=>[n,first+n-1])));
    }
    const twelveRows=[[3,6,9,12],[2,5,8,11],[1,4,7,10]];
    await checkPlate(twelveRows,64);
    for(let n=1;n<=12;n++){
      await key(63+n).click();
      assert.equal(await page.locator('#naga-map-button').innerText(),`Side ${n}`);
      assert.equal(await page.locator('#naga-assignment').getAttribute('data-button'),String(63+n));
    }
    assert.equal(await page.evaluate(()=>Razer.controlsDirty),false);
    // Legacy scroll-mode overrides must not be editable or sent back on save.
    const initialControls=await page.evaluate(()=>structuredClone(Razer.status.settings.controls));
    await page.evaluate(()=>{
      const status=structuredClone(Razer.status),p=status.settings.controls.profiles[0];
      p.buttons={3:'Tab',64:'LeftCtrl+1',106:null};
      status.settings.controls.profiles.push({...structuredClone(p),id:'wow',name:'WOW'});
      Razer.updateProfiles({...Razer.library,controls:status.settings.controls,revision:Razer.library.revision});
      Razer.controls=Razer.controlsCopy(status.settings.controls);Razer.renderControls();
    });
    await surface('top');
    await key(1).click();
    assert.ok(await page.locator('#naga-assignment').isDisabled());
    await key(106).click();
    const scrollMode=page.locator('#naga-assignment[data-button="106"]');
    assert.equal(await scrollMode.isDisabled(),true);
    assert.equal(await scrollMode.inputValue(),'original');
    assert.equal(await scrollMode.locator('option').count(),1);
    assert.equal(await page.locator('#naga-pick').isHidden(),true);
    await page.evaluate(()=>Razer.pickButton(106));
    assert.equal(await page.locator('#picker').evaluate(e=>e.classList.contains('open')),false);
    for(const view of ['1','4','3']){
      await page.locator('#naga-view').selectOption(view);
      await surface('top');
      assert.equal(await scrollMode.isDisabled(),true);
    }
    await manage();
    await page.locator('#naga-profile').selectOption('wow');
    await closeManager();
    await page.locator('#naga-save').click();
    await page.waitForFunction(()=>!Razer.controlsSending&&!Razer.controlsDirty);
    assert.equal(await scrollMode.isDisabled(),true);
    const migrated=await page.evaluate(async()=>(await invoke('get_status')).razer.settings.controls);
    for(const profile of migrated.profiles){
      assert.deepEqual(profile.buttons,{3:'Tab',64:'LeftCtrl+1'});
    }
    await page.evaluate(async controls=>{await invoke('save_app_profiles',{controls,revision:Razer.library.revision,copies:{}});await Razer.refreshProfiles();},initialControls);
    await manage();
    await page.locator('#naga-profile').selectOption('default');
    await closeManager();
    await surface('side');
    // Physical wheel scrolling must reach the controls without pushing the
    // fixed device/settings header outside the window.
    await page.mouse.move(1100,600);await page.mouse.wheel(0,700);
    await page.waitForFunction(()=>document.querySelector('#razer-page').scrollTop>100);
    assert.ok((await page.locator('#btn-settings').boundingBox()).y>=0);
    assert.equal(await page.evaluate(()=>document.scrollingElement.scrollTop),0);
    await page.mouse.wheel(0,-2000);
    await page.waitForFunction(()=>document.querySelector('#razer-page').scrollTop===0);
    assert.equal(await page.locator('#naga-enabled').isChecked(),false);
    await manage();
    await page.locator('#naga-add').click();
    await page.locator('#naga-name').fill('Game');await page.locator('#naga-name').press('Tab');
    await page.locator('#naga-apps').fill('game.exe, editor.exe');await page.locator('#naga-apps').press('Tab');await closeManager();
    await page.locator('#naga-dpi input[type=number]').nth(2).fill('1800');await page.locator('#naga-dpi input[type=number]').nth(2).press('Tab');
    await page.locator('#naga-polling').selectOption('1000');
    await key(75).click();
    await page.locator('#naga-pick').click();
    await page.locator('#picker-tabs [data-tab="shortcuts"]').click();
    await page.locator('#picker-body [data-shortcut]').filter({hasText:'Back'}).click();
    assert.deepEqual(await page.evaluate(()=>Razer.profile().buttons[75]),{command:'Back',keys:'LeftAlt+Left'});
    assert.equal(await page.locator('#naga-map-action').innerText(),'Back');
    await key(64).click();
    await page.locator('#naga-buttons select[data-button="64"]').selectOption('dpi_shift');
    await key(65).click();
    await page.locator('#naga-buttons select[data-button="65"]').selectOption('profile_next');
    await key(66).click();
    await page.locator('#naga-pick').click();
    await page.locator('#picker-tabs [data-tab="keyboard"]').click();
    await page.locator('#picker-body [data-code="C"]').click();
    assert.equal(await page.evaluate(()=>Razer.profile().buttons[66]),'C');
    await page.locator('#naga-view').selectOption('4');
    await checkPlate([[2,4,6],[1,3,5]],80);
    await page.locator('#naga-buttons select[data-button="80"]').selectOption('dpi_cycle');
    await page.locator('#naga-view').selectOption('1');
    await checkPlate([[1,2]],74);
    await page.locator('#naga-buttons select[data-button="74"]').selectOption('disabled');
    await page.locator('#naga-view').selectOption('3');
    assert.equal(await page.locator('#naga-buttons select[data-button="64"]').inputValue(),'dpi_shift');
    await page.locator('#naga-macros summary').click();
    await page.locator('#naga-macro-list [data-act="add"]').click();
    await page.locator('#naga-macro-edit .macro-name').fill('Combo');await page.locator('#naga-macro-edit .macro-name').press('Tab');
    await page.locator('#naga-macro-edit .macro-mode').selectOption('repeat_while_held');
    await key(67).click();
    await page.locator('#naga-pick').click();
    await page.locator('#picker-tabs [data-tab="macros"]').click();
    await page.locator('#picker-body [data-macro="Combo"]').click();
    await page.locator('#naga-macro-edit .macro-name').fill('Combo renamed');await page.locator('#naga-macro-edit .macro-name').press('Tab');
    assert.deepEqual(await page.evaluate(()=>Razer.profile().buttons[67]),{macro:'Combo renamed'});
    // Live status and lighting acknowledgements must not erase control drafts.
    await page.evaluate(()=>Razer.update({...Razer.status,connection:'Wireless receiver'}));
    assert.equal(await page.locator('#naga-name').inputValue(),'Game');
    await page.locator('#naga-save').click();await page.waitForFunction(()=>!Razer.controlsSending&&!Razer.controlsDirty);
    assert.equal(await page.evaluate(()=>Razer.status.settings.controls.profiles[1].dpi[2]),1800);
    assert.deepEqual(await page.evaluate(()=>Razer.status.settings.controls.profiles[1].buttons[75]),{command:'Back',keys:'LeftAlt+Left'});
    assert.equal(await page.evaluate(()=>Razer.status.settings.controls.enabled),false);
    // Client validation blocks invalid DPI and leaves the accepted copy unchanged.
    await page.locator('#naga-shift').fill('99');await page.locator('#naga-shift').press('Tab');
    const revision=await page.evaluate(()=>Razer.status.controls_revision);
    await page.locator('#naga-save').click();assert.equal(await page.evaluate(()=>Razer.status.controls_revision),revision);
    assert.equal(await page.evaluate(()=>Razer.controlsDirty),true);
    await page.locator('#naga-discard').click();assert.equal(await page.locator('#naga-shift').inputValue(),'400');
    await manage();await page.locator('#naga-copy').click();assert.equal(await page.evaluate(()=>Razer.controls.profiles.length),3);
    assert.deepEqual(await page.evaluate(()=>Razer.profile().apps),[]);
    await page.locator('#app-discard').click();await closeManager();assert.equal(await page.evaluate(()=>Razer.controls.profiles.length),2);
    await manage();
    await page.locator('#naga-profile').selectOption({label:'Game'});
    await closeManager();
    await page.locator('#naga-enabled').check();await manage();await page.locator('#naga-use').click();await closeManager();
    await page.waitForFunction(()=>!Razer.controlsSending&&Razer.status.controls_active);
    assert.equal(await page.evaluate(()=>Razer.status.settings.controls.automatic),false);
    assert.equal(await page.locator('#naga-active').innerText(),'Active: Game · 1800 DPI · 12-button plate');
    // A saved-file acknowledgement must not present the previous hardware
    // profile/DPI as confirmation while the mouse is still applying bindings.
    const pendingView=await page.evaluate(()=>{
      const original=structuredClone(Razer.status);
      Razer.update({...original,controls_pending:true});
      const view={active:document.querySelector('#naga-active').textContent,
        feedback:document.querySelector('#naga-feedback').textContent,
        saveDisabled:document.querySelector('#naga-save').disabled};
      Razer.update({...original,controls_pending:false});return view;
    });
    assert.deepEqual(pendingView,{active:'Applying controls to mouse…',feedback:'Applying controls to mouse…',saveDisabled:true});
    assert.equal(await page.locator('#naga-active').innerText(),'Active: Game · 1800 DPI · 12-button plate');
    // Recording is cancelled on device navigation without overwriting the macro.
    await page.evaluate(()=>Razer.update({...Razer.status,last_input:'DPI up released'}));
    assert.equal(await page.locator('#naga-last-input').innerText(),'Last button: DPI up released');
    assert.equal(await page.locator('#naga-active').innerText(),'Active: Game · 1800 DPI · 12-button plate');
    await page.locator('#naga-macro-edit [data-act="record"]').click();
    await page.waitForFunction(()=>Razer.macroEd.recording);
    await page.locator('#dev-tabs [data-dev="microphone"]').click();
    assert.equal(await page.evaluate(()=>Razer.macroEd.recording),false);
    await page.locator('#dev-tabs [data-dev="razer"]').click();
    assert.equal(await page.locator('#naga-macro-edit [data-act="record"]').innerText(),'RECORD');
    await page.locator('#razer-page').screenshot({path:'target/diagnostics/naga-controls.png'});
    await page.setViewportSize({width:720,height:820});
    await checkPlate(twelveRows,64);
    await page.screenshot({path:'target/diagnostics/naga-controls-narrow.png'});
    assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true,
      JSON.stringify(await page.evaluate(()=>[...document.querySelectorAll('#razer-page *')].filter(e=>e.getBoundingClientRect().right>innerWidth).slice(0,8).map(e=>({id:e.id,tag:e.tagName,class:e.className,right:e.getBoundingClientRect().right})))));
    assert.deepEqual(errors,[]);
    console.log('Naga controls UI: scroll-mode protection/migration, profiles, DPI validation, plate assignments, macro rename, draft/save isolation, manual activation, recording cleanup and narrow layout passed.');
  } finally {await browser.close();}
})().catch(e=>{console.error(e);process.exit(1);});
