const assert = require('node:assert/strict');
const {chromium} = require('playwright');
(async()=>{
    const browser = await chromium.launch({channel:'msedge',headless:true});
    try {
        const page = await browser.newPage({viewport:{width:1180,height:900}});
        const errors=[]; page.on('pageerror',error=>errors.push(error.message));
        await page.goto((process.env.GNEXUS_TEST_URL || 'http://127.0.0.1:8765') + '/?lang=en&kb=us');
        const quick = page.locator('#quick-light-modes');
        await page.waitForSelector('#quick-light-modes [data-mode="auto"][aria-pressed="true"]');
        await page.setViewportSize({width:980,height:760}); // supported minimum main-window size
        const bounds = await quick.boundingBox();
        assert.ok(bounds && bounds.x >= 0 && bounds.x + bounds.width <= 980 && bounds.y < 180);
        assert.equal(await page.locator('#quick-light-status').innerText(),'Bridge off');
        await quick.getByRole('button',{name:'SignalRGB'}).click();
        await page.waitForSelector('#light-enabled',{state:'attached'});
        await page.waitForFunction(()=>document.querySelector('#light-status').textContent.includes('disabled'));
        assert.equal(await page.locator('#light-idle').inputValue(),'10');
        await page.locator('label:has(#light-enabled)').click();
        await page.locator('#light-idle').fill('12');
        await page.waitForTimeout(1200); // incoming status must preserve unsaved edits
        assert.equal(await page.locator('#light-idle').inputValue(),'12');
        await page.locator('#light-save').click();
        assert.equal((await page.evaluate(()=>invoke('get_lighting'))).settings.idle_minutes,12);
        for (const mode of ['signalrgb','nexus','auto']) {
            await page.locator(`#light-modes [data-mode="${mode}"]`).click();
            assert.equal((await page.evaluate(()=>invoke('get_lighting'))).mode,mode);
        }
        await page.locator('#light-devices label:has([value="microphone"])').click();
        await page.locator('#light-save').click();
        assert.equal((await page.evaluate(()=>invoke('get_lighting'))).settings.devices.includes('microphone'),false);
        await page.locator('#light-deck-install').click();
        await page.evaluate(()=>closeSheets());
        for (const mode of ['nexus','signalrgb','auto']) {
            await quick.locator(`[data-mode="${mode}"]`).click();
            await page.waitForSelector(`#quick-light-modes [data-mode="${mode}"][aria-pressed="true"]`);
            assert.equal((await page.evaluate(()=>invoke('get_lighting'))).mode,mode);
            if (mode==='signalrgb') assert.equal(await page.locator('#quick-light-status').innerText(),'Waiting for stream');
        }
        await page.evaluate(()=>invoke('select_lighting',{mode:'nexus'})); // another controller changed the shared source
        await page.waitForSelector('#quick-light-modes [data-mode="nexus"][aria-pressed="true"]');
        assert.equal((await page.evaluate(()=>invoke('get_lighting'))).settings.idle_minutes,12);
        await page.locator('#dev-tabs [data-dev="keyboard"]').click();
        await page.locator('#kb-keys [data-key="G1"]').click();
        await page.locator('#picker-tabs [data-tab="macros"]').click();
        await page.locator('#picker [data-lighting="signalrgb"]').click();
        assert.equal(await page.evaluate(()=>Keyboard.draft.profile.banks.M1.G1.lighting),'signalrgb');
        assert.match(await page.locator('#kb-keys [data-key="G1"]').innerText(),/SignalRGB/);
        assert.deepEqual(errors,[]);
        console.log('Lighting UI passed: top switch, bridge setup, external changes, idle settings, device selection and G915 assignment.');
    } finally {await browser.close();}
})().catch(error=>{console.error(error);process.exit(1);});
