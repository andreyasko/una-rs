// Measures the stage 5 spike's stores in headless Chrome (docs/stage5-spike.md, "Method"). For each store, RUNS
// times: a fresh Chrome profile (empty HTTP cache, no compiled wasm, empty OPFS and IndexedDB) loads the page cold
// (boot, keep 1,000 activities, sync a 1,000-change answer, read the first page, 100 writes through the outbox),
// then the same profile reloads it (reopen: boot and the first page from what was kept). Memory is read over CDP:
// the JS heap of the page and of each worker, and the wasm linear memory the worker reports. Prints medians and
// writes every run to web/spike/results.json. Not part of the app.
//
//   node web/spike/fixture.mjs && RUNS=7 node web/spike/measure.mjs [lean sqlite core tanstack tanstack-sync]
import { writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { launch } from './chrome.mjs';
import { serve } from './serve.mjs';

const PORT = Number(process.env.PORT ?? 8309);
const RUNS = Number(process.env.RUNS ?? 7);
const STORES = process.argv.slice(2).length ? process.argv.slice(2) : ['lean', 'sqlite', 'core', 'tanstack', 'tanstack-sync'];
const url = (store, phase) =>
    store.startsWith('tanstack') ? `http://localhost:${PORT}/tanstack/?phase=${phase}&mode=${store === 'tanstack' ? 'mutations' : 'sync'}` : `http://localhost:${PORT}/sync/?variant=${store}&phase=${phase}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function visit(page, address) {
    const workers = [];
    const attached = (p) => p.targetInfo.type === 'worker' && workers.push(p.sessionId);
    page.on('Target.attachedToTarget', attached);
    await page.send('Target.setAutoAttach', { autoAttach: true, waitForDebuggerOnStart: false, flatten: true });
    await page.send('Page.navigate', { url: address });
    let result;
    for (let i = 0; i < 600 && result === undefined; i++) {
        await sleep(50);
        result = await page.evaluate('window.result').catch(() => undefined);
        if (result === null) result = undefined;
    }
    if (!result) throw new Error(`no result from ${address}`);
    // Garbage the run left is collected before the heap is read: what stays is what the store holds.
    await page.send('HeapProfiler.collectGarbage').catch(() => {});
    result.page_heap = (await page.send('Runtime.getHeapUsage')).usedSize;
    result.worker_heap = 0;
    for (const s of workers) {
        await page.send('HeapProfiler.collectGarbage', {}, s).catch(() => {});
        result.worker_heap += (await page.send('Runtime.getHeapUsage', {}, s).catch(() => ({ usedSize: 0 }))).usedSize;
    }
    return result;
}

const median = (xs) => {
    const s = xs.filter((x) => typeof x === 'number').sort((a, b) => a - b);
    return s.length ? s[Math.floor(s.length / 2)] : null;
};
const at = (o, path) => path.split('.').reduce((v, k) => v?.[k], o);

process.setMaxListeners(0);
const server = await serve(PORT);
const all = {};
let version;
try {
    for (const store of STORES) {
        all[store] = [];
        for (let run = 0; run < RUNS; run++) {
            const chrome = await launch();
            version = chrome.version;
            try {
                const cold = await visit(chrome.page, url(store, 'cold'));
                if (cold.error) throw new Error(`${store}: ${cold.error}`);
                const reopen = store === 'core' ? null : await visit(chrome.page, url(store, 'reopen'));
                if (reopen?.error) throw new Error(`${store} reopen: ${reopen.error}`);
                all[store].push({ cold, reopen });
            } finally {
                await chrome.stop();
            }
        }
    }
} finally {
    server.close();
}

const rows = [
    ['boot (page: worker or module to ready)', 'cold.boot_ms'],
    ['  of which: load the JS glue / bundle', 'cold.boot.import_ms'],
    ['  of which: wasm instantiated / IndexedDB opened', 'cold.boot.init_ms'],
    ['  of which: open the store', 'cold.boot.open_ms'],
    ['keep 1,000 activities (a first page load)', 'cold.scenario.keep_ms'],
    ['make the sync request (1,000 holds)', 'cold.scenario.request_ms'],
    ['apply a 1,000-change answer', 'cold.scenario.apply_ms'],
    ['read the first 50 (in the store)', 'cold.scenario.list_ms'],
    ['100 writes through the outbox', 'cold.scenario.outbox_ms'],
    ['100 writes sent as each is made', 'cold.scenario.outbox_online_ms'],
    ['first 50 to the page (round trip, parsed)', 'cold.first_page_ms'],
    ['reopen: boot', 'reopen.boot_ms'],
    ['reopen: to the first page on screen', 'reopen.to_first_page_ms'],
    ['UI thread blocked by long tasks, cold', 'cold.main_blocked_ms'],
    ['  the longest of them', 'cold.main_longest_ms'],
    ['JS heap, page (bytes)', 'cold.page_heap'],
    ['JS heap, worker (bytes)', 'cold.worker_heap'],
    ['wasm linear memory (bytes)', 'cold.scenario.memory'],
];
console.log(`Chrome ${version}, ${RUNS} runs, medians (ms unless bytes)`);
console.log(['', ...STORES].join(' | '));
for (const [label, path] of rows) {
    console.log([label, ...STORES.map((s) => {
        const m = median(all[s].map((r) => at(r, path)));
        return m === null ? '-' : m >= 1000 && path.includes('heap') || path.includes('memory') ? String(m) : m.toFixed(1);
    })].join(' | '));
}
const checks = STORES.map((s) => `${s}: home ${at(all[s][0], 'cold.home')} kept, reopen ${at(all[s][0], 'reopen.home') ?? '-'}, applied ${JSON.stringify(at(all[s][0], 'cold.scenario.applied'))}`);
console.log(checks.join('\n'));
writeFileSync(fileURLToPath(new URL('./results.json', import.meta.url)), JSON.stringify({ chrome: version, runs: RUNS, all }, null, 1));
