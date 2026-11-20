// Drives headless Chrome over the DevTools protocol (no dependencies):
//   node measure.mjs timing   cold loads on a throttled mobile profile
//   node measure.mjs offline  sign in, navigate, react offline, reload offline, reconnect
// Chrome must be listening: --headless=new --remote-debugging-port=9333
const BASE = process.env.BASE ?? 'http://localhost:8140';
const POST = process.env.POST;
const cdp = await (async () => {
    const tab = await (await fetch('http://127.0.0.1:9333/json/new?about:blank', { method: 'PUT' })).json();
    const ws = new WebSocket(tab.webSocketDebuggerUrl);
    await new Promise((r) => (ws.onopen = r));
    let id = 0;
    const waits = new Map();
    const events = [];
    ws.onmessage = (m) => {
        const msg = JSON.parse(m.data);
        if (msg.id && waits.has(msg.id)) { waits.get(msg.id)(msg); waits.delete(msg.id); } else events.push(msg);
    };
    const send = (method, params = {}) => new Promise((r) => { const i = ++id; waits.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });
    return { send, events, close: () => ws.close() };
})();
const { send } = cdp;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const evaluate = async (expr) => (await send('Runtime.evaluate', { expression: expr, awaitPromise: true, returnByValue: true })).result?.result?.value;
async function go(url) { await send('Page.navigate', { url }); await waitFor('document.readyState === "complete"'); }
async function waitFor(expr, ms = 15000) {
    for (const t0 = Date.now(); Date.now() - t0 < ms; await sleep(100)) if (await evaluate(`!!(${expr})`)) return true;
    throw new Error('timed out: ' + expr + ' ' + JSON.stringify(await evaluate(`[location.href, performance.getEntriesByName('una-interactive').length, window.__content, document.body.innerHTML.slice(0,200)]`)));
}
// Lighthouse's mobile profile: 150 ms RTT, 1.6 Mbps down, 750 kbps up, 4x CPU.
const MOBILE = { offline: false, latency: 150, downloadThroughput: 1.6e6 / 8, uploadThroughput: 750e3 / 8 };
await send('Page.enable'); await send('Network.enable'); await send('Runtime.enable');

if (process.argv[2] === 'timing') {
    await send('Emulation.setCPUThrottlingRate', { rate: 4 });
    await send('Emulation.setDeviceMetricsOverride', { width: 412, height: 823, deviceScaleFactor: 2, mobile: true });
    await send('Network.setBypassServiceWorker', { bypass: true });
    await send('Page.addScriptToEvaluateOnNewDocument', { source: `(() => { const tick = () => { if (document.querySelector('main article.post, main form, main li, main .error')) { if (!window.__content) window.__content = performance.now(); } else requestAnimationFrame(tick); }; requestAnimationFrame(tick); })()` });
    const out = {};
    for (const [name, path] of [['post (una-rs HTML)', `/posts/${POST}`], ['feed (shell + API)', '/'], ['studio (shell + lazy chunk)', '/studio']]) {
        const runs = [];
        for (let i = 0; i < 3; i++) {
            // WARM=1: a repeat visit, the app's files already in the HTTP cache.
            if (process.env.WARM) {
                await send('Network.clearBrowserCookies');
                await send('Network.emulateNetworkConditions', { offline: false, latency: 0, downloadThroughput: -1, uploadThroughput: -1 });
                await go(BASE + path);
                await sleep(500);
            } else {
                await send('Network.clearBrowserCache'); await send('Network.clearBrowserCookies');
                await send('Storage.clearDataForOrigin', { origin: BASE, storageTypes: 'all' });
                await send('Network.setCacheDisabled', { cacheDisabled: true });
            }
            await send('Network.emulateNetworkConditions', MOBILE);
            await go(BASE + path);
            await waitFor(`performance.getEntriesByName('una-interactive').length && window.__content`);
            await sleep(300);
            runs.push(await evaluate(`(() => {
                const fcp = performance.getEntriesByName('first-contentful-paint')[0]?.startTime;
                const ti = performance.getEntriesByName('una-interactive')[0]?.startTime;
                const js = performance.getEntriesByType('resource').filter(r => r.name.endsWith('.js')).reduce((a, r) => a + r.transferSize, 0);
                const all = performance.getEntriesByType('resource').reduce((a, r) => a + r.transferSize, 0) + performance.getEntriesByType('navigation')[0].transferSize;
                const assetsEnd = Math.round(Math.max(0, ...performance.getEntriesByType('resource').filter(r => /\.(js|wasm)$/.test(r.name)).map(r => r.responseEnd)));
                return { assetsEnd, fcp: Math.round(fcp), content: Math.round(window.__content), interactive: Math.round(Math.max(ti, window.__content)), jsBytes: js, allBytes: all };
            })()`));
        }
        runs.sort((a, b) => a.fcp - b.fcp);
        out[name] = runs[1];
        out[name].runs = runs.map((r) => `${r.fcp}/${r.content}/${r.assetsEnd}/${r.interactive}`).join(' ');
    }
    console.log(JSON.stringify(out, null, 2));
} else {
    const log = (...a) => console.log(...a);
    await go(BASE + '/');
    log('login', await evaluate(`fetch('/api/v1/auth/login', {method:'POST', headers:{'content-type':'application/json','idempotency-key':crypto.randomUUID()}, body: JSON.stringify({email:'seed1@example.test', password:'password', client:'web'})}).then(r => r.status)`));
    await go(BASE + '/');
    log('sw ready', await evaluate(`navigator.serviceWorker.ready.then(() => true)`));
    await go(BASE + '/'); // now controlled by the worker
    await waitFor(`document.querySelector('a.open')`);
    log('controlled by sw', await evaluate('!!navigator.serviceWorker.controller'));
    const nav0 = await evaluate(`performance.getEntriesByType('navigation').length`);
    await evaluate(`document.querySelector('a.open').click()`);
    await waitFor(`location.pathname.startsWith('/posts/') && document.querySelectorAll('article.post').length === 1`);
    const id = await evaluate(`location.pathname.split('/')[2]`);
    log('client-side navigation to', await evaluate('location.pathname'), 'full loads', nav0, '->', await evaluate(`performance.getEntriesByType('navigation').length`));
    const before = await evaluate(`document.querySelector('article.post button').getAttribute('aria-pressed') + ' ' + document.querySelector('article.post button span').textContent`);
    await send('Network.emulateNetworkConditions', { offline: true, latency: 0, downloadThroughput: -1, uploadThroughput: -1 });
    await sleep(300);
    await evaluate(`document.querySelector('article.post button').click()`);
    await sleep(500);
    log('offline: before', before, 'after', await evaluate(`document.querySelector('article.post button').getAttribute('aria-pressed') + ' ' + document.querySelector('article.post button span').textContent`), '|', await evaluate(`document.querySelector('.net').textContent`));
    await go(BASE + location_safe(id));
    await waitFor(`document.querySelector('article.post')`);
    log('reloaded offline:', await evaluate(`document.querySelector('.net').textContent + ' | pressed=' + document.querySelector('article.post button').getAttribute('aria-pressed')`));
    await go(BASE + '/never-visited');
    await waitFor(`document.querySelector('nav.top')`);
    log('unvisited path offline:', await evaluate(`document.querySelector('main')?.textContent.slice(0, 80)`));
    await send('Network.emulateNetworkConditions', { offline: false, latency: 0, downloadThroughput: -1, uploadThroughput: -1 });
    await go(BASE + location_safe(id));
    await waitFor(`document.querySelector('.net').textContent === 'online'`);
    await sleep(1500); log('back online:', await evaluate(`document.querySelector('.net').textContent`));
    log('server says', await evaluate(`fetch('/api/v1/feed-posts/${'${id}'}'.replace('${'${id}'}', '${id}'), {cache:'no-store'}).then(r => r.json()).then(a => JSON.stringify(a.object.viewer?.reaction) + ' reactions=' + a.object.stats.reactions)`));
}
function location_safe(id) { return '/posts/' + id; }
cdp.close();
process.exit(0);
