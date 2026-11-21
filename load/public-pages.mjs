// Pages for guests (docs/web-public.md): each path asked for N times in a
// row as a guest, as HTML and as the JSON it is made from
// (`GET /api/v1/layout/resolve`), with the latency of each, so the
// difference is what rendering adds over the client's own first request.
// The server's own split (`resolve_us`, `render_us`) is in its log at
// `UNA_TELEMETRY__LOG_FILTER=warn,una_web=debug`; `--log <file>` reads it.
//
//   node load/public-pages.mjs --base http://127.0.0.1:8270 --n 200 /updates /posts/<id> ...
//   node load/public-pages.mjs --log server.log

import { readFileSync } from 'node:fs';

const args = process.argv.slice(2);
const option = (name, fallback) => {
    const at = args.indexOf(name);
    if (at < 0) return fallback;
    const [value] = args.splice(at, 2).slice(1);
    return value;
};
const base = option('--base', 'http://127.0.0.1:8080');
const n = Number(option('--n', '200'));
const log = option('--log', null);
const paths = args;

const pct = (sorted, p) => sorted[Math.min(sorted.length - 1, Math.floor((sorted.length * p) / 100))];
const ms = (x) => `${x.toFixed(1)} ms`;

async function time(url, headers = {}) {
    const latencies = [];
    let bytes = 0;
    for (let i = 0; i < n; i++) {
        const t0 = performance.now();
        const r = await fetch(url, { headers });
        bytes = (await r.arrayBuffer()).byteLength;
        latencies.push(performance.now() - t0);
    }
    latencies.sort((a, b) => a - b);
    return { p50: pct(latencies, 50), p99: pct(latencies, 99), bytes };
}

if (paths.length) {
    console.log(`| Path | HTML p50 / p99 | its JSON p50 / p99 | HTML bytes | 304 p50 |`);
    console.log(`|---|---|---|---|---|`);
    for (const path of paths) {
        const page = await time(base + path);
        const json = await time(`${base}/api/v1/layout/resolve?platform=web&path=${encodeURIComponent(path)}`);
        const tag = (await fetch(base + path)).headers.get('etag');
        const held = await time(base + path, { 'if-none-match': tag });
        console.log(`| \`${path}\` | ${ms(page.p50)} / ${ms(page.p99)} | ${ms(json.p50)} / ${ms(json.p99)} | ${page.bytes} | ${ms(held.p50)} |`);
    }
}

if (log) {
    const by = new Map();
    for (const line of readFileSync(log, 'utf8').split('\n')) {
        if (!line.includes('rendered a page for guests')) continue;
        // Without the terminal's colours.
        const plain = line.replace(/\x1b\[[0-9;]*m/g, '');
        const path = /path="?([^"\s]+)/.exec(plain)?.[1];
        const resolve = Number(/resolve_us=(\d+)/.exec(plain)?.[1]);
        const render = Number(/render_us=(\d+)/.exec(plain)?.[1]);
        if (!path) continue;
        const seen = by.get(path) ?? { resolve: [], render: [] };
        seen.resolve.push(resolve / 1000);
        seen.render.push(render / 1000);
        by.set(path, seen);
    }
    console.log(`\n| Path | pages | resolve p50 / p99 | render p50 / p99 |`);
    console.log(`|---|---|---|---|`);
    for (const [path, seen] of by) {
        seen.resolve.sort((a, b) => a - b);
        seen.render.sort((a, b) => a - b);
        console.log(`| \`${path}\` | ${seen.render.length} | ${ms(pct(seen.resolve, 50))} / ${ms(pct(seen.resolve, 99))} | ${ms(pct(seen.render, 50))} / ${ms(pct(seen.render, 99))} |`);
    }
}
