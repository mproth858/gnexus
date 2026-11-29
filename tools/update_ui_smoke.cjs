const assert = require('node:assert/strict');
const path = require('node:path');
const {pathToFileURL} = require('node:url');
const {chromium} = require('playwright');

(async () => {
    const browser = await chromium.launch({channel:'msedge', headless:true});
    try {
        const page = await browser.newPage();
        // Run the production UI with only the mock Tauri backend. Simulate
        // release changes and failures without ever starting a real installer.
        await page.addInitScript(() => {
            window.updateCalls = [];
            window.release = '1.6.0';
            Object.defineProperty(window, '__TAURI__', {
                configurable:true, set(tauri) {
                    const original = tauri.core.invoke;
                    tauri.core.invoke = async (name, args) => {
                        if (name === 'check_update') {
                            window.updateCalls.push(name);
                            if (window.release === 'offline') throw Error('Offline');
                            return window.release;
                        }
                        if (name === 'install_update') {
                            window.updateCalls.push(args.version);
                            throw Error('Signature verification failed');
                        }
                        return original(name, args);
                    };
                    Object.defineProperty(window, '__TAURI__', {value:tauri});
                }
            });
        });
        const uri = pathToFileURL(path.resolve(__dirname,'../crates/g13-gui/ui/index.html')).href;
        await page.goto(uri + '?lang=en');
        await page.locator('#update-available').click();
        assert.equal(await page.locator('#update-install').isVisible(),true);
        assert.deepEqual(await page.evaluate(() => window.updateCalls), ['check_update']);
        await page.locator('#update-install').click();
        await page.waitForFunction(() => document.querySelector('#update-status').textContent.includes('verification failed'));
        assert.deepEqual(await page.evaluate(() => window.updateCalls), ['check_update','1.6.0']);
        await page.evaluate(() => { window.release = 'offline'; });
        await page.locator('#update-check').click();
        await page.waitForFunction(() => document.querySelector('#update-status').textContent.includes('Offline'));
        await page.evaluate(() => { window.release = null; });
        await page.locator('#update-check').click();
        await page.waitForFunction(() => document.querySelector('#update-status').textContent.includes('up to date'));
        assert.equal(await page.locator('#update-install').isVisible(),false);
        await page.goto(uri + '?os=linux');
        assert.deepEqual(await page.evaluate(() => window.updateCalls), []);
        console.log('Update UI passed availability, explicit install, errors, retry, current version and Windows-only checks.');
    } finally { await browser.close(); }
})().catch(error => { console.error(error); process.exitCode=1; });
