// Two tabs of one profile on the Rust core's store (docs/stage5-spike.md, "Two tabs"): opfs-sahpool holds its
// files' sync access handles, which are exclusive, so a second worker can't open the same pool while the first
// has it. Prints what the second tab got, and what it gets once the first tab is closed. Not part of the app.
import { launch } from './chrome.mjs';
import { serve } from './serve.mjs';

const PORT = Number(process.env.PORT ?? 8309);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function visit(page, url, ms = 8000) {
    await page.send('Page.navigate', { url });
    for (let waited = 0; waited < ms; waited += 50) {
        await sleep(50);
        const r = await page.evaluate('window.result').catch(() => undefined);
        if (r) return r;
    }
    return { error: `no answer in ${ms} ms` };
}

const server = await serve(PORT);
const chrome = await launch();
try {
    const first = await visit(chrome.page, `http://localhost:${PORT}/sync/?variant=lean&phase=cold`);
    console.log('first tab:', first.error ?? `home ${first.home}`);
    const second = await chrome.newPage();
    const got = await visit(second, `http://localhost:${PORT}/sync/?variant=lean&phase=reopen`);
    console.log('second tab, while the first is open:', got.error ?? `home ${got.home}`);
    await chrome.page.send('Page.navigate', { url: 'about:blank' });
    await sleep(500);
    const after = await visit(second, `http://localhost:${PORT}/sync/?variant=lean&phase=reopen`);
    console.log('second tab, after the first left:', after.error ?? `home ${after.home}`);
} finally {
    await chrome.stop();
    server.close();
}
