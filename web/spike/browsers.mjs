// The browsers stage 5's gate runs in (docs/stage5-spike.md, "The browser gate"), behind one small interface:
// `open(name)` answers `{ version, page, newPage(), stop() }`, and a page has `goto(url)`, `eval(expression)`
// (awaits a promise and answers its value) and `close()`.
//
//   chrome    the installed Chrome, through Playwright, in a persistent profile of its own
//   firefox   Playwright's Firefox, the same way
//   webkit    Playwright's WebKit, the same way
//   safari    Safari through safaridriver (SAFARI_PORT, default 9349), which `safaridriver --enable` allows once
//
// Each opens a fresh profile in a temporary directory and removes it at stop. A persistent context, not
// Playwright's default ephemeral one, because a private session may refuse OPFS. Safari's automation session
// keeps its own data, apart from the person's; the gate clears OPFS before a cold run (clear.html).
// Not part of the app: `npm ci` in web/spike, then `npx playwright install webkit firefox`.
import { spawn } from 'node:child_process';
import { existsSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const withTimeout = (promise, ms, what) =>
    Promise.race([promise, sleep(ms).then(() => Promise.reject(new Error(`${what}: no answer in ${ms} ms`)))]);

function chromeBinary() {
    const candidates = [process.env.CHROME, '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', '/usr/bin/google-chrome'].filter(Boolean);
    return candidates.find((c) => existsSync(c));
}

async function playwright(name) {
    const pw = await import('playwright');
    const type = { chrome: pw.chromium, firefox: pw.firefox, webkit: pw.webkit }[name];
    const dir = mkdtempSync(join(tmpdir(), `una-gate-${name}-`));
    const options = { headless: true };
    if (name === 'chrome') options.executablePath = chromeBinary();
    const context = await type.launchPersistentContext(dir, options);
    const wrap = (page) => ({
        goto: (url) => page.goto(url),
        eval: (expression, ms = 30_000) => withTimeout(page.evaluate(expression), ms, expression),
        close: () => page.close(),
    });
    const page = wrap(context.pages()[0] ?? (await context.newPage()));
    const version = `${name === 'chrome' ? 'Chrome' : type.name()} ${await page.eval('navigator.userAgent')}`;
    return {
        version,
        page,
        newPage: async () => wrap(await context.newPage()),
        stop: async () => {
            await context.close().catch(() => {});
            rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
        },
    };
}

async function safari() {
    const port = Number(process.env.SAFARI_PORT ?? 9349);
    if (await fetch(`http://127.0.0.1:${port}/status`).then(() => true, () => false)) {
        throw new Error(`Something already answers on port ${port} (SAFARI_PORT)`);
    }
    const driver = spawn('safaridriver', ['-p', String(port)], { stdio: ['ignore', 'ignore', 'pipe'] });
    let stderr = '';
    driver.stderr.on('data', (d) => (stderr += d));
    let exited = false;
    driver.on('exit', () => (exited = true));
    const kill = () => !exited && driver.kill('SIGTERM');
    process.on('exit', kill);
    const base = `http://127.0.0.1:${port}`;
    for (let i = 0; i < 50 && !exited; i++) {
        if (await fetch(`${base}/status`).then(() => true, () => false)) break;
        await sleep(100);
    }
    if (exited) throw new Error(`safaridriver exited: ${stderr.trim()}`);
    const call = async (method, path, body) => {
        const r = await fetch(`${base}${path}`, { method, headers: { 'content-type': 'application/json' }, body: body && JSON.stringify(body) });
        const json = await r.json();
        if (json.value?.error) throw new Error(`${json.value.error}: ${json.value.message}`);
        return json.value;
    };
    let session;
    try {
        session = (await call('POST', '/session', { capabilities: { alwaysMatch: { browserName: 'safari' } } })).sessionId;
    } catch (e) {
        kill();
        throw e;
    }
    const s = `/session/${session}`;
    let current;
    const focus = async (handle) => {
        if (current !== handle) await call('POST', `${s}/window`, { handle });
        current = handle;
    };
    const wrap = (handle) => ({
        goto: async (url) => (await focus(handle), call('POST', `${s}/url`, { url })),
        // WebDriver awaits a promise a script returns (its "execute script" algorithm).
        eval: async (expression, ms = 30_000) => (await focus(handle), withTimeout(call('POST', `${s}/execute/sync`, { script: `return (${expression});`, args: [] }), ms, expression)),
        close: async () => {
            await focus(handle);
            await call('DELETE', `${s}/window`);
            current = undefined;
        },
    });
    current = await call('GET', `${s}/window`);
    const page = wrap(current);
    const caps = await call('GET', `${s}/window`).then(() => page.eval('navigator.userAgent'));
    return {
        version: `Safari ${caps}`,
        page,
        newPage: async () => wrap((await call('POST', `${s}/window/new`, { type: 'tab' })).handle),
        stop: async () => {
            await call('DELETE', s).catch(() => {});
            kill();
            for (let i = 0; i < 30 && !exited; i++) await sleep(100);
        },
    };
}

/** Opens `name` (chrome, firefox, webkit or safari) with a fresh profile. */
export function open(name) {
    return name === 'safari' ? safari() : playwright(name);
}
