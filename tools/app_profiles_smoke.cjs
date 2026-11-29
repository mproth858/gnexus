// The UI dev server runs on loopback. No hardware or installed settings are used.
const assert = require("node:assert/strict");
const { chromium } = require("playwright");

(async () => {
  const browser = await chromium.launch({ channel: "msedge", headless: true });
  try {
    const page = await browser.newPage({ viewport: { width: 900, height: 720 } });
    const errors = [];
    page.on("pageerror", error => errors.push(error.message));
    const locator = selector => page.locator(selector);
    await page.goto("http://127.0.0.1:8765/?lang=en&nonaga&nomouse&nohs");
    await page.waitForFunction(() => Razer.library && S.devicesReady && S.dto);
    assert.equal(await locator('#dev-tabs [data-dev="razer"]').isVisible(),false);
    await locator("#app-manage").click();
    assert.deepEqual(await locator("#app-device-links select").evaluateAll(nodes=>nodes.map(n=>n.dataset.link)),["g13"]);
    await locator("#naga-add").click();
    await locator("#naga-name").fill("Raid");
    await locator("#naga-apps").fill("raid.exe");
    await locator('#app-device-links [data-link="g13"]').selectOption({label:"Demo"});
    await locator("#naga-use").click();
    await page.waitForFunction(() => !Razer.controlsDirty && Razer.library.controls.profiles.length===2);
    const raid=await page.evaluate(()=>Razer.library.active);
    assert.equal(await page.evaluate(()=>Razer.library.controls.profiles[1].links.g13),"demo");
    await locator("#app-profiles [data-close]").click();
    await locator('#dev-tabs [data-dev="keyboard"]').click();
    await locator('#kb-banks [data-bank="M2"]').click();
    await page.waitForFunction(()=>!Keyboard.saving && Keyboard.bank==="M2");
    await locator("#kb-brightness-on").check();
    await locator("#kb-save").click();
    await page.waitForFunction(()=>!Keyboard.saving && !Keyboard.dirty);
    assert.equal(await page.evaluate(()=>Keyboard.status.settings.banks.M2.brightness),100);
    await locator("#app-switch").selectOption("default");
    await page.waitForFunction(()=>Keyboard.status.app_profile==="default" && !Razer.controlsDirty);
    assert.equal(await page.evaluate(()=>Keyboard.bank),"M1");
    assert.equal(await page.evaluate(()=>Keyboard.draft.banks.M2.brightness),null);
    await locator("#kb-brightness-on").check();
    await locator("#app-switch").selectOption(raid);
    await page.waitForFunction(id=>Keyboard.status.app_profile===id && !Razer.controlsDirty,raid);
    assert.equal(await locator("#kb-save").isDisabled(),true);
    assert.match(await locator("#kb-feedback").textContent(),/Return to the app profile/);
    await locator("#kb-reset").click();
    assert.equal(await page.evaluate(()=>Keyboard.draftScope),raid);
    assert.equal(await page.evaluate(()=>Keyboard.draft.banks.M2.brightness),100);
    await locator("#app-switch").selectOption("@auto");
    await page.waitForFunction(()=>Razer.library.controls.automatic && !Razer.controlsDirty);
    assert.equal(await page.evaluate(()=>Razer.library.active),"default");

    await page.goto("http://127.0.0.1:8765/?lang=en&nonaga&nomouse&nohs&nokb&nomic&nog13");
    await page.waitForFunction(()=>S.devicesReady && Razer.library);
    assert.equal(await locator("#app-switch").isEnabled(),true);
    await locator("#app-manage").click();
    assert.equal(await locator("#app-device-links select").count(),0);
    assert.deepEqual(errors,[]);
    console.log("Shared profiles UI passed with the Naga unplugged and with all devices disconnected.");
  } finally { await browser.close(); }
})().catch(error=>{ console.error(error); process.exitCode=1; });
