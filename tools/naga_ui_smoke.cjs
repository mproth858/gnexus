// Run with the UI dev server on localhost:8765 and Playwright available.
const assert = require('node:assert/strict');
const {chromium} = require('playwright');
(async()=>{
  const browser=await chromium.launch({channel:'msedge',headless:true});
  try {
    const page=await browser.newPage({viewport:{width:1180,height:900}});
    const errors=[];page.on('pageerror',e=>errors.push(e.message));
    await page.goto('http://127.0.0.1:8765/?lang=en&kb=us');
    await page.waitForFunction(()=>Razer.status?.connected);
    await page.locator('#dev-tabs [data-dev="razer"]').click();
    assert.equal(await page.locator('#razer-page').isVisible(),true);
    assert.equal(await page.locator('.stage').isVisible(),false);
    await page.locator('#razer-enabled').check();
    await page.locator('#razer-logo').fill('#123456');
    await page.evaluate(()=>Razer.update({...Razer.status,connection:'Wireless receiver'}));
    assert.equal(await page.locator('#razer-logo').inputValue(),'#123456');
    await page.locator('#razer-save').click();
    await page.waitForFunction(()=>!Razer.sending && Razer.status.settings.colors[4]==='#123456');
    await page.locator('#razer-logo').fill('#ffffff');
    await page.locator('#razer-reset').click();
    assert.equal(await page.locator('#razer-logo').inputValue(),'#123456');
    await page.evaluate(()=>Razer.update({...Razer.status,synapse_running:true}));
    assert.equal(await page.locator('#razer-enabled').isDisabled(),true);
    await page.evaluate(()=>Razer.update({...Razer.status,synapse_running:false}));
    await page.evaluate(()=>openSettings());
    await page.locator('#set-tabs [data-tab="lighting"]').click();
    await page.locator('#light-devices label:has([value="razer"])').click();
    await page.locator('#light-save').click();
    assert.ok((await page.evaluate(()=>invoke('get_lighting'))).settings.devices.includes('razer'));
    await page.evaluate(()=>closeSheets());
    await page.locator('#dev-tabs [data-dev="microphone"]').click();
    assert.equal(await page.locator('#razer-page').isVisible(),false);
    assert.equal(await page.locator('#microphone-page').isVisible(),true);
    await page.screenshot({path:'target/diagnostics/naga-ui-other-tab.png'});
    await page.locator('#dev-tabs [data-dev="razer"]').click();
    await page.screenshot({path:'target/diagnostics/naga-ui.png'});
    assert.deepEqual(errors,[]);
    console.log('Naga UI: navigation, saved colors, draft preservation, conflict guard and bridge participation passed.');
  } finally {await browser.close();}
})().catch(e=>{console.error(e);process.exit(1);});

