// UI-only hot-plug regression: no real hardware handles or user settings.
const assert=require('node:assert/strict');
const path=require('node:path');
const {chromium}=require(require.resolve('playwright',{paths:[path.resolve('target/ui-test')]}));
(async()=>{
  const browser=await chromium.launch({channel:'msedge',headless:true});
  try{
    const page=await browser.newPage({viewport:{width:1180,height:900}});
    page.setDefaultTimeout(8000);
    const errors=[];page.on('pageerror',e=>{errors.push(e.message);console.error(e.stack);});
    const visible=()=>page.locator('#dev-tabs [data-dev]:visible').evaluateAll(nodes=>nodes.map(n=>n.dataset.dev));
    await page.goto('http://127.0.0.1:8765/?lang=en');
    await page.waitForFunction(()=>S.dto && S.devicesReady);
    assert.deepEqual(await visible(),['g13','mouse','headset','microphone','razer','keyboard']);
    assert.equal(await page.locator('#dev-tabs [data-dev="g13"]').getAttribute('class'),'on',
      'initial discovery preserves the G13 default instead of selecting whichever status arrives first');
    await page.goto('http://127.0.0.1:8765/?lang=en&nog13');
    await page.waitForFunction(()=>S.dto && S.devicesReady);
    assert.equal(await page.locator('#dev-tabs [data-dev="mouse"]').getAttribute('class'),'on');
    await page.goto('http://127.0.0.1:8765/?lang=en&nomouse&nohs&nomic');
    await page.waitForFunction(()=>S.dto && Razer.status?.connected && Keyboard.status?.connected);
    assert.deepEqual(await visible(),['g13','razer','keyboard']);
    await page.locator('#dev-tabs [data-dev="razer"]').click();
    await page.evaluate(()=>Razer.update({...Razer.status,connected:false}));
    assert.deepEqual(await visible(),['g13','keyboard']);
    assert.equal(await page.locator('#dev-tabs [data-dev="g13"]').getAttribute('class'),'on');
    await page.evaluate(()=>{S.connected=false;renderStatus();});
    assert.deepEqual(await visible(),['keyboard']);
    assert.equal(await page.locator('#keyboard-page').isVisible(),true);
    await page.evaluate(()=>Keyboard.update({...Keyboard.status,connected:false}));
    assert.deepEqual(await visible(),[]);
    assert.equal(await page.locator('#no-devices').isVisible(),true);
    assert.equal(await page.locator('.stage').isVisible(),false);
    assert.equal(await page.locator('#razer-page').isVisible(),false);
    await page.evaluate(()=>openSettings());
    assert.equal(await page.locator('#set-tabs [data-tab="mouse"]').isVisible(),false);
    assert.equal(await page.locator('#set-tabs [data-tab="headset"]').isVisible(),false);
    await page.locator('#set-tabs [data-tab="lighting"]').click();
    await page.waitForFunction(()=>document.querySelector('#light-status').textContent.includes('disabled'));
    assert.equal(await page.locator('#light-no-devices').isVisible(),true);
    // Hidden choices retain their saved state when unrelated bridge settings save.
    assert.equal(await page.locator('#light-devices input[value="mouse"]').isChecked(),true);
    await page.locator('#light-save').click();
    assert.ok((await page.evaluate(()=>invoke('get_lighting'))).settings.devices.includes('mouse'));
    await page.evaluate(()=>{closeSheets();Razer.update({...Razer.status,connected:true});});
    assert.deepEqual(await visible(),['razer']);
    assert.equal(await page.locator('#no-devices').isVisible(),false);
    assert.equal(await page.locator('#razer-page').isVisible(),true);
    assert.deepEqual(await page.locator('#ov-devs [data-dev]:not(.off)').evaluateAll(nodes=>nodes.map(n=>n.dataset.dev)),['razer']);
    await page.evaluate(()=>showDevice('mouse'));
    assert.equal(await page.locator('#razer-page').isVisible(),true,'cannot navigate to disconnected hardware');
    await page.evaluate(()=>{S.connected=true;renderStatus();});
    assert.deepEqual(await visible(),['g13','razer']);
    assert.equal(await page.locator('#razer-page').isVisible(),true,'reconnection keeps the current connected device selected');
    await page.goto('http://127.0.0.1:8765/?lang=en&nog13&nomouse&nohs&nomic&nokb&nonaga');
    await page.waitForFunction(()=>S.dto && Razer.status && Keyboard.status);
    assert.deepEqual(await visible(),[]);
    assert.equal(await page.locator('#no-devices').isVisible(),true);
    await page.goto('http://127.0.0.1:8765/?lang=en&nog13&nomouse&nohs&nomic&nokb&nonaga#overlay');
    await page.reload(); // A hash-only navigation does not initialize a new overlay window.
    await page.waitForFunction(()=>S.dto && Razer.status && document.querySelector('#ov-name').textContent==='No devices connected');
    assert.equal(await page.locator('#no-devices').isVisible(),true);
    assert.equal(await page.locator('#ov-name').innerText(),'No devices connected');
    assert.deepEqual(errors,[]);
    console.log('Connected devices UI: filtering, disconnect fallback, reconnect, empty startup/overlay and saved lighting choices passed.');
  }finally{await browser.close();}
})().catch(e=>{console.error(e);process.exitCode=1;});
