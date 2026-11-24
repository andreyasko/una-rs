// Headless Chrome over the DevTools protocol for the stage 5 spike (as web/scripts/e2e.mjs starts it): its own
// profile in a temporary directory and its own CDP port (CDP_PORT, default 9309), stopped by its PID at the end.
// Not part of the app.
import { spawn } from 'node:child_process';
import { existsSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function chromeBinary() {
    const candidates = [
        process.env.CHROME,
        '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
        '/Applications/Chromium.app/Contents/MacOS/Chromium',
        '/usr/bin/google-chrome',
        '/usr/bin/chromium',
    ].filter(Boolean);
    const found = candidates.find((c) => existsSync(c));
    if (!found) throw new Error('No Chrome: set CHROME');
    return found;
}

/** Starts Chrome with a fresh profile; answers `{ page, version, stop }`. */
export async function launch({ port = Number(process.env.CDP_PORT ?? 9309), profile } = {}) {
    if (await fetch(`http://127.0.0.1:${port}/json/version`).then(() => true, () => false)) {
        throw new Error(`Something already answers CDP on port ${port}`);
    }
    const dir = profile ?? mkdtempSync(join(tmpdir(), 'una-spike-chrome-'));
    const chrome = spawn(
        chromeBinary(),
        ['--headless=new', `--remote-debugging-port=${port}`, `--user-data-dir=${dir}`, '--no-first-run', '--no-default-browser-check', '--disable-background-timer-throttling', '--disable-renderer-backgrounding', 'about:blank'],
        { stdio: 'ignore' },
    );
    let exited = false;
    chrome.on('exit', () => (exited = true));
    const stop = async ({ keepProfile = false } = {}) => {
        if (!exited) chrome.kill('SIGTERM');
        for (let i = 0; i < 30 && !exited; i++) await sleep(100);
        if (!exited) chrome.kill('SIGKILL');
        if (!keepProfile) rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
    };
    process.on('exit', () => !exited && chrome.kill('SIGKILL'));
    let version;
    for (let i = 0; i < 100 && !version; i++) {
        await sleep(100);
        version = await fetch(`http://127.0.0.1:${port}/json/version`).then((r) => r.json()).catch(() => null);
    }
    if (!version) throw new Error('Chrome did not start');
    /** Another tab in the same profile. */
    const newPage = async () => connect((await (await fetch(`http://127.0.0.1:${port}/json/new?about:blank`, { method: 'PUT' })).json()).webSocketDebuggerUrl);
    const page = await newPage();
    return { page, newPage, version: version.Browser, stop, profile: dir };
}

/** A CDP session over one target's socket, with flat sessions for the workers it attaches to. */
async function connect(url) {
    const ws = new WebSocket(url);
    await new Promise((r, j) => ((ws.onopen = r), (ws.onerror = j)));
    let seq = 0;
    const waits = new Map();
    const handlers = new Map();
    ws.onmessage = (m) => {
        const msg = JSON.parse(m.data);
        if (msg.id && waits.has(msg.id)) {
            const w = waits.get(msg.id);
            waits.delete(msg.id);
            msg.error ? w.reject(new Error(JSON.stringify(msg.error))) : w.resolve(msg.result);
            return;
        }
        for (const h of handlers.get(msg.method) ?? []) h(msg.params, msg.sessionId);
    };
    const send = (method, params = {}, sessionId) =>
        new Promise((resolve, reject) => {
            const id = ++seq;
            waits.set(id, { resolve, reject });
            ws.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
        });
    const on = (method, h) => handlers.set(method, [...(handlers.get(method) ?? []), h]);
    /** Evaluates `expression` in the page (awaiting a promise) and answers its value. */
    const evaluate = async (expression, sessionId) => {
        const r = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true }, sessionId);
        if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
        return r.result.value;
    };
    return { send, on, evaluate, close: () => ws.close() };
}
