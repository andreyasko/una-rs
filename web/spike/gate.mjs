// Stage 5's browser gate (docs/stage5-spike.md, "The browser gate"): the Rust core's lean build in each browser.
// For each browser:
//
// 1. RUNS times, a fresh profile: OPFS cleared, the cold flow (boot, keep 1,000 activities, sync a 1,000-change
//    answer, read the first page, 100 writes through the outbox), then a reload (reopen), as measure.mjs does.
//    The cold page also opens an OPFS file with a sync access handle in the worker (probe), and the store says
//    which SQLite it runs and with which `synchronous` and `journal_mode` (info).
// 2. One leader tab: tab A takes the Web Lock and opens the store; tab B, in the same profile, waits on the lock
//    and reads the first page through A over a BroadcastChannel; A is closed, and B takes the lock and opens the
//    store itself, trying again while A's worker still holds the access handles (sync/leader.html).
// 3. The app's Content Security Policy on every file, as una-web sends it: once as it is, once with
//    'wasm-unsafe-eval' in script-src (serve.mjs, /csp-app/ and /csp-wasm/), and then the page under one and
//    the worker's script under the other (`?worker=`), to see which response's policy the worker's wasm obeys.
//
// GATE_SKIP=timings,leader runs the rest alone.
//
// Prints a table and writes every run to web/spike/results-gate.json. Not part of the app.
//
//   node web/spike/fixture.mjs && crates/una-sync-wasm/build.sh
//   RUNS=7 node web/spike/gate.mjs [chrome firefox webkit safari]
import { writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { open } from './browsers.mjs';
import { serve } from './serve.mjs';

const PORT = Number(process.env.PORT ?? 8309);
const RUNS = Number(process.env.RUNS ?? 7);
const VARIANT = process.env.VARIANT ?? 'lean';
const SKIP = (process.env.GATE_SKIP ?? '').split(',');
const BROWSERS = process.argv.slice(2).length ? process.argv.slice(2) : ['chrome', 'firefox', 'webkit', 'safari'];
const origin = `http://localhost:${PORT}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function result(page, url) {
    await page.goto(url);
    const r = await page.eval('window.result', 60_000);
    if (!r) throw new Error(`no result from ${url}`);
    return r;
}
async function until(page, expression, ms = 30_000) {
    for (let waited = 0; waited < ms; waited += 100) {
        const v = await page.eval(expression).catch(() => undefined);
        if (v) return v;
        await sleep(100);
    }
    return undefined;
}
const clear = (page, prefix = '') => result(page, `${origin}${prefix}/clear.html`);

async function timings(name) {
    const runs = [];
    for (let run = 0; run < RUNS; run++) {
        const browser = await open(name);
        try {
            await clear(browser.page);
            const cold = await result(browser.page, `${origin}/sync/?variant=${VARIANT}&phase=cold`);
            const reopen = cold.error ? null : await result(browser.page, `${origin}/sync/?variant=${VARIANT}&phase=reopen`);
            runs.push({ version: browser.version, cold, reopen });
            if (cold.error || reopen?.error) break;
        } finally {
            await browser.stop();
        }
    }
    return runs;
}

async function leader(name) {
    const browser = await open(name);
    try {
        await clear(browser.page);
        const a = browser.page;
        await a.goto(`${origin}/sync/leader.html?variant=${VARIANT}`);
        const first = await until(a, 'window.state.ready || window.state.error ? window.state : null', 60_000);
        if (!first?.ready) return { error: `the first tab never led: ${JSON.stringify(first ?? (await a.eval('window.state')))}` };
        const b = await browser.newPage();
        await b.goto(`${origin}/sync/leader.html?variant=${VARIANT}`);
        await sleep(500);
        const waiting = await b.eval('window.state');
        const via = await b.eval(`(async () => {
            const t = performance.now();
            const page = JSON.parse(await window.viaLeader('list', { name: 'home', limit: 50 }));
            return { ms: performance.now() - t, first: page.length, home: await window.viaLeader('count', { name: 'home' }) };
        })()`).catch((e) => ({ error: String(e.message ?? e) }));
        const closed = Date.now();
        await a.close();
        const took = await until(b, 'window.state.ready || window.state.error ? window.state : null', 30_000);
        return {
            first: { home: first.home, info: first.info },
            follower_led_while_waiting: waiting.leader,
            locks: waiting.locks,
            channel: waiting.channel,
            via_leader: via,
            takeover: took?.ready
                ? { ms: took.ready_at - closed, lock_ms: took.lock_at - closed, opens: took.opens, home: took.home, last_open_error: took.last_open_error ?? null }
                : { error: JSON.stringify(took ?? (await b.eval('window.state'))) },
        };
    } finally {
        await browser.stop();
    }
}

async function csp(name) {
    const browser = await open(name);
    const out = {};
    try {
        // Both under one policy, then the page under one and the worker's script under the other: which response's
        // policy the worker's wasm answers to.
        const cases = {
            app: ['app', 'app'],
            wasm: ['wasm', 'wasm'],
            page_app_worker_wasm: ['app', 'wasm'],
            page_wasm_worker_app: ['wasm', 'app'],
        };
        for (const [name, [page, worker]] of Object.entries(cases)) {
            await clear(browser.page, `/csp-${page}`);
            const url = `${origin}/csp-${page}/sync/?variant=${VARIANT}&phase=cold&worker=/csp-${worker}/sync/worker.js`;
            const r = await result(browser.page, url).catch((e) => ({ error: String(e.message ?? e) }));
            out[name] = r.error ? { error: r.error.slice(0, 120) } : { home: r.home };
        }
    } finally {
        await browser.stop();
    }
    return out;
}

const median = (xs) => {
    const s = xs.filter((x) => typeof x === 'number').sort((a, b) => a - b);
    return s.length ? s[Math.floor(s.length / 2)] : null;
};
const at = (o, path) => path.split('.').reduce((v, k) => v?.[k], o);

process.setMaxListeners(0);
const server = await serve(PORT);
const all = {};
try {
    for (const name of BROWSERS) {
        const out = (all[name] = {});
        try {
            out.runs = SKIP.includes('timings') ? [] : await timings(name);
            out.version = out.runs[0]?.version;
            if (!SKIP.includes('leader')) out.leader = await leader(name).catch((e) => ({ error: String(e.message ?? e) }));
            out.csp = await csp(name).catch((e) => ({ error: String(e.message ?? e) }));
        } catch (e) {
            out.error = String(e.message ?? e);
        }
        console.error(`${name}: done${out.error ? ` (${out.error})` : ''}`);
    }
} finally {
    server.close();
}

const rows = [
    ['boot, cold (page: worker to ready)', 'cold.boot_ms'],
    ['  of which: glue loaded', 'cold.boot.import_ms'],
    ['  of which: wasm instantiated', 'cold.boot.init_ms'],
    ['  of which: store opened', 'cold.boot.open_ms'],
    ['keep 1,000 activities', 'cold.scenario.keep_ms'],
    ['make the sync request', 'cold.scenario.request_ms'],
    ['apply the 1,000-change answer', 'cold.scenario.apply_ms'],
    ['read the first 50 (in the store)', 'cold.scenario.list_ms'],
    ['first 50 to the page (round trip)', 'cold.first_page_ms'],
    ['100 writes through the outbox', 'cold.scenario.outbox_ms'],
    ['reopen: boot', 'reopen.boot_ms'],
    ['reopen: to the first page', 'reopen.to_first_page_ms'],
    ['UI thread in long tasks, cold', 'cold.main_blocked_ms'],
    ['wasm linear memory (bytes)', 'cold.scenario.memory'],
];
const fmt = (m, path) => (m === null ? 'n/a' : path.includes('memory') ? String(m) : m.toFixed(1));
console.log(`${RUNS} runs, medians (ms unless noted), variant ${VARIANT}`);
console.log(['', ...BROWSERS].join(' | '));
for (const [label, path] of rows) {
    console.log([label, ...BROWSERS.map((b) => fmt(median((all[b].runs ?? []).filter((r) => !r.cold.error).map((r) => at(r, path))), path))].join(' | '));
}
for (const b of BROWSERS) {
    const o = all[b];
    const cold = o.runs?.[0]?.cold;
    console.log(`\n${b}: ${o.version ?? o.error}`);
    if (!cold) continue;
    console.log(`  cold: ${cold.error ?? `home ${cold.home}, reopen ${o.runs[0].reopen?.home}, applied ${JSON.stringify(cold.scenario?.applied)}, sent ${cold.scenario?.outbox_sent}`}`);
    console.log(`  probe: ${JSON.stringify(cold.probe)}  store: ${JSON.stringify(cold.info)}`);
    console.log(`  leader: ${JSON.stringify(o.leader)}`);
    console.log(`  csp: ${JSON.stringify(o.csp)}`);
}
writeFileSync(fileURLToPath(new URL('./results-gate.json', import.meta.url)), JSON.stringify({ runs: RUNS, variant: VARIANT, all }, null, 1));
// A browser driver can leave a handle open (Playwright's Firefox in a container did): the run is over.
process.exit(0);
