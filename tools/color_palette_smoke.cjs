// Shared picker regression checks against the UI mock; no device settings touched.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const http = require('node:http');
const {chromium} = require(require.resolve('playwright', {paths:[path.resolve('target/ui-test')]}));

(async () => {
  const root = path.resolve('crates/g13-gui/ui');
  const server = http.createServer((req,res) => {
    const url = new URL(req.url,'http://localhost');
    const file = path.resolve(root, '.' + (url.pathname === '/' ? '/index.html' : decodeURIComponent(url.pathname)));
    if (!file.startsWith(root + path.sep)) return res.writeHead(403).end();
    fs.readFile(file,(err,data) => {
      if (err) return res.writeHead(404).end();
      res.setHeader('Content-Type',file.endsWith('.js')?'text/javascript':file.endsWith('.css')?'text/css':'text/html');res.end(data);
    });
  });
  await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
  const browser = await chromium.launch({channel:'msedge',headless:true});
  try {
    const page = await browser.newPage({viewport:{width:1180,height:900}});
    const errors=[];page.on('pageerror',e=>errors.push(e.message));
    await page.goto(`http://127.0.0.1:${server.address().port}/?lang=en&kb=us`);
    await page.waitForFunction(()=>Keyboard.draft && S.dto);
    await page.locator('#dev-tabs [data-dev="keyboard"]').click();
    await page.locator('#kb-lighting').check();
    const original = await page.locator('#kb-color').inputValue();
    await page.locator('#kb-color').click();
    await page.locator('#colorpick.open').waitFor();
    assert.equal(await page.locator('#cp-presets [data-c]').count(),12);
    await page.locator('#cp-presets [data-c="#FF0000"]').click();
    await page.locator('#cp-cancel').click();
    assert.equal(await page.locator('#kb-color').inputValue(),original);
    await page.locator('#kb-color').click();
    await page.locator('#cp-hex').fill('#1256ab');
    await page.locator('#cp-save-color').click();
    await page.locator('#cp-custom [data-c="#1256AB"]').waitFor();
    await page.locator('#cp-save-color').click();
    await page.waitForFunction(()=>!CP.paletteSaving);
    assert.equal(await page.locator('#cp-custom [data-c]').count(),1);
    fs.mkdirSync('target/color-palette-test',{recursive:true});
    await page.screenshot({path:'target/color-palette-test/g915.png'});
    await page.locator('#cp-ok').click();
    assert.equal(await page.evaluate(()=>Keyboard.draft.color.toUpperCase()),'#1256AB');
    await page.locator('#kb-key-colors > summary').click();
    await page.locator('#kb-paint-color').click();
    await page.locator('#cp-custom [data-c="#1256AB"]').click();
    await page.locator('#cp-ok').click();
    assert.equal(await page.locator('#kb-paint-color').inputValue(),'#1256ab');
    await page.locator('#kb-paint-wasd').click();
    await page.locator('#kb-paint-apply').click();
    assert.equal(await page.evaluate(()=>Keyboard.draft.key_colors.W),'#1256AB');
    // Reload simulates a new picker session, then use the same palette on G13.
    await page.reload();
    await page.waitForFunction(()=>S.dto);
    await page.locator('#color-btn').click();
    await page.locator('#cp-custom [data-c="#1256AB"]').waitFor();
    await page.locator('#cp-custom [data-c="#1256AB"]').click();
    assert.equal(await page.locator('#cp-hex').inputValue(),'#1256AB');
    await page.locator('#cp-cancel').click();
    for (const [device,field] of [['razer','#razer-logo'],['microphone','#mic-zones input[type=color]']]) {
      await page.locator(`#dev-tabs [data-dev="${device}"]`).click();
      if (device==='microphone') await page.locator('#mic-lighting-enabled').check();
      await page.locator(field).first().click();
      await page.locator('#cp-custom [data-c="#1256AB"]').click();
      await page.locator('#cp-ok').click();
      assert.equal(await page.locator(field).first().inputValue(),'#1256ab');
    }
    await page.locator('#mic-zones input[type=color]').first().click();
    await page.setViewportSize({width:800,height:600});
    const rect = await page.locator('#colorpick').boundingBox();
    assert.ok(rect.y>=0 && rect.y+rect.height<=600);
    await page.screenshot({path:'target/color-palette-test/compact.png'});
    await page.locator('#cp-custom [data-remove-color="#1256AB"]').click();
    await page.waitForFunction(()=>document.querySelectorAll('#cp-custom [data-c]').length===0);
    assert.deepEqual(await page.evaluate(()=>invoke('color_palette')),[]);
    assert.deepEqual(errors,[]);
    console.log('Color picker passed: presets, save/deduplicate, reload, shared devices, G915 base/per-key, cancel, remove, compact layout.');
  } finally {await browser.close();await new Promise(resolve=>server.close(resolve));}
})().catch(e=>{console.error(e);process.exitCode=1;});
