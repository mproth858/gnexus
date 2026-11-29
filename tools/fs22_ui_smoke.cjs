// Exercise the actual editor through the loopback mock backend.
const assert = require("node:assert/strict");
const {chromium} = require("playwright");

(async () => {
  const browser = await chromium.launch({channel:"msedge",headless:true});
  try {
    const page = await browser.newPage({viewport:{width:960,height:720}});
    const errors = [];
    page.on("pageerror",e => errors.push(e.message));
    const tab = page.locator('#dev-tabs [data-dev="pedal"]');
    const el = id => page.locator("#"+id);
    const pageUrl = "http://127.0.0.1:8765/?lang=en&nonaga&nomouse&nohs&nokb&nomic&nog13";
    await page.goto(pageUrl);
    await page.waitForFunction(() => S.devicesReady);
    assert.equal(await tab.isVisible(),false);
    await page.goto(pageUrl+"&fs22");
    await page.waitForFunction(() => S.devicesReady && Razer.library && FootSwitch.status?.connected);
    assert.equal(await tab.isVisible(),true);
    assert.equal(await el("fs-page").isVisible(),true);
    assert.equal(await el("fs-onboard").innerText(),"B");
    await el("fs-mode").selectOption("action");
    await el("fs-pick").click();
    assert.equal(await page.locator('#picker-tabs [data-tab="macros"]').isVisible(),false);
    await page.locator('#picker-tabs [data-tab="mouse"]').click();
    assert.equal(await page.locator('#picker-body [data-mouse]').count(),5);
    await page.locator('#picker-tabs [data-tab="shortcuts"]').click();
    await page.locator('#picker-body button').getByText("Copy",{exact:true}).first().click();
    await el("fs-save").click();
    await page.waitForFunction(()=>FootSwitch.status.assignment?.command==="Copy" && !FootSwitch.saving);
    assert.match(await el("fs-onboard").innerText(),/C/);
    await el("fs-mode").selectOption("sequence");
    await el("fs-sequence").fill("bogus");
    assert.equal(await el("fs-save").isEnabled(),false);
    await el("fs-sequence").fill("T E S T Enter");
    await el("fs-save").click();
    await page.waitForFunction(()=>FootSwitch.status.assignment?.sequence?.length===5);
    assert.equal(await el("fs-onboard").innerText(),"Key sequence (5 keys)");
    await el("fs-mode").selectOption("original"); // keep this edit pinned to Default
    await el("app-manage").click();
    await el("naga-add").click();
    await el("naga-name").fill("Pedal test");
    await el("naga-use").click();
    await page.waitForFunction(()=>!Razer.controlsDirty && FootSwitch.status.app_profile!=="default");
    await page.locator("#app-profiles [data-close]").click();
    assert.equal(await el("fs-save").isEnabled(),false);
    assert.match(await el("fs-feedback").innerText(),/Return to the app profile/);
    await el("fs-discard").click();
    await el("app-switch").selectOption("default");
    await page.waitForFunction(()=>FootSwitch.status.app_profile==="default");
    assert.equal(await el("fs-mode").inputValue(),"sequence");
    assert.equal(await el("fs-sequence").inputValue(),"T E S T Enter");
    await el("fs-mode").selectOption("original");
    await el("fs-save").click();
    await page.waitForFunction(()=>FootSwitch.status.assignment===null);
    assert.equal(await el("fs-onboard").innerText(),"B");
    assert.deepEqual(errors,[]);
    console.log("FS22 visibility, picker, sequences, profile isolation and original assignment passed");
  } finally {await browser.close();}
})().catch(e=>{console.error(e);process.exitCode=1;});
