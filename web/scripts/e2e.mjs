// The app in a real browser against a real una serve: headless Chrome over
// the DevTools protocol (as spike/solid/a11y.mjs drives it), with trusted
// key and mouse events, so Tab moves focus as it does for a person. It
// prints each check as PASS or FAIL with what it saw, and exits 1 if any
// failed.
//
//   BASE=http://localhost:8160 UNA_BIN=../target/debug/una node scripts/e2e.mjs [--json out.json] [--shots dir]
//
// scripts/e2e-server.sh starts that server on a fresh, seeded database and
// runs this. The script makes its own accounts through the API on BASE (a
// member, and an admin given the role with `una admin grant-role`, who turns
// on two-factor as una-rs asks of admins). Their passwords are random and
// never printed. It finds parts by role and by the `data-ui` attributes the
// app and its wrappers set, never by UI SDK's own attributes; chunks by
// dist/.vite/manifest.json.
//
// Chrome: CHROME, else the usual install paths; it is started here with its
// own profile on CDP_PORT (default 8164), which must be free, and stopped
// at the end (Browser.close, then SIGKILL), or killed if the run throws.

import { spawn, execFileSync } from 'node:child_process';
import { createHmac, randomBytes } from 'node:crypto';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const BASE = process.env.BASE ?? 'http://localhost:8160';
const API = BASE + '/api/v1';
const UNA_BIN = process.env.UNA_BIN ?? fileURLToPath(new URL('../../target/debug/una', import.meta.url));
const CDP_PORT = Number(process.env.CDP_PORT ?? 8164);
const args = process.argv.slice(2);
const opt = (name) => {
    const i = args.indexOf(name);
    return i >= 0 ? args[i + 1] : null;
};
const JSON_OUT = opt('--json');
const SHOTS = opt('--shots');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// ---------- The build's chunks, by source ----------
const manifest = JSON.parse(readFileSync(fileURLToPath(new URL('../dist/.vite/manifest.json', import.meta.url)), 'utf8'));
const chunkOf = (src) => manifest[src]?.file?.split('/').pop();
const STUDIO_CHUNK = chunkOf('src/studio/studio.tsx');
const UI_CHUNKS = Object.entries(manifest)
    .filter(([src]) => src.startsWith('src/ui/') || src.includes('node_modules/@ui-sdk/'))
    .map(([, c]) => c.file.split('/').pop());

// ---------- Accounts, through the API ----------
const password = () => randomBytes(18).toString('base64url');
const tag = randomBytes(4).toString('hex');
async function api(method, path, body, token) {
    const headers = { accept: 'application/json' };
    if (body !== undefined) headers['content-type'] = 'application/json';
    if (token) headers.authorization = `Bearer ${token}`;
    const res = await fetch(API + path, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) });
    const text = await res.text();
    const json = text ? JSON.parse(text) : null;
    if (!res.ok) throw new Error(`${method} ${path}: ${res.status} ${json?.code ?? ''}`);
    return json;
}
async function register(name, handle) {
    const account = { email: `web-e2e-${handle}-${tag}@example.test`, password: password(), name };
    const r = await api('POST', '/auth/register', { email: account.email, password: account.password, display_name: name, handle: `${handle}${tag}`, client: 'native' });
    account.token = r.session.token;
    return account;
}

// RFC 6238, as una-rs checks it: 30 s steps, one step of drift, each step once.
function base32(s) {
    const alphabet = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567';
    let bits = '';
    for (const c of s.replace(/=+$/, '').toUpperCase()) bits += alphabet.indexOf(c).toString(2).padStart(5, '0');
    return Buffer.from(bits.match(/.{8}/g).map((b) => parseInt(b, 2)));
}
function totpAt(secret, step) {
    const counter = Buffer.alloc(8);
    counter.writeBigInt64BE(BigInt(step));
    const d = createHmac('sha1', secret).update(counter).digest();
    const o = d[d.length - 1] & 0x0f;
    return String((d.readUInt32BE(o) & 0x7fffffff) % 1_000_000).padStart(6, '0');
}
/** The next code una-rs accepts: a step after the last one used, at most one ahead of now. */
async function nextCode(account) {
    for (;;) {
        const now = Math.floor(Date.now() / 1000 / 30);
        const step = Math.max(now, (account.lastStep ?? -1) + 1);
        if (step <= now + 1) {
            account.lastStep = step;
            return totpAt(account.secret, step);
        }
        await sleep(1000);
    }
}

console.log(`Setting up accounts on ${BASE}`);
const member = await register('Mira Member', 'mira');
// Signed up and confirmed: una-rs's members may make more profiles.
execFileSync(UNA_BIN, ['admin', 'grant-role', member.email, 'member', '--verify-email'], { stdio: 'ignore' });
let memberProfiles = 1;
try {
    await api('POST', '/profiles', { kind: 'organization', display_name: 'Mira Studio Co' }, member.token);
    memberProfiles = 2;
} catch (e) {
    console.log(`(no second profile for the member: ${e.message})`);
}
const other = await register('Yuri Other', 'yuri');
const admin = await register('Ada Admin', 'ada');
execFileSync(UNA_BIN, ['admin', 'grant-role', admin.email, 'admin', '--verify-email'], { stdio: 'ignore' });
const setup = await api('POST', '/me/2fa/totp', undefined, admin.token);
admin.secret = base32(setup.secret);
await api('POST', '/me/2fa/totp/confirm', { code: await nextCode(admin) }, admin.token);
await api('POST', '/me/confirm', { password: admin.password, code: await nextCode(admin) }, admin.token);
await api('PATCH', '/admin/i18n/languages/ru', { enabled: true }, admin.token);
const originalName = (await api('GET', '/branding')).name;
const words = (await api('GET', '/i18n/en')).messages;
const fill = (key, args) => words[key].replace(/\{(\w+)\}/g, (_, k) => args[k]);

/** A browser session for `account` (client "web"), as the cookies una-rs sets: what another tab's sign-in leaves. */
async function webCookies(account) {
    const res = await fetch(API + '/auth/login', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ email: account.email, password: account.password, client: 'web' }) });
    if (!res.ok) throw new Error(`web sign-in: ${res.status}`);
    return res.headers.getSetCookie().map((c) => {
        const [pair, ...attrs] = c.split(';').map((x) => x.trim());
        const at = pair.indexOf('=');
        return { name: pair.slice(0, at), value: pair.slice(at + 1), httpOnly: attrs.some((a) => /^httponly$/i.test(a)) };
    });
}

// ---------- Chrome ----------
function chromeBinary() {
    const candidates = [
        process.env.CHROME,
        '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
        '/usr/bin/google-chrome',
        '/usr/bin/google-chrome-stable',
        '/usr/bin/chromium',
        '/usr/bin/chromium-browser',
    ].filter(Boolean);
    const found = candidates.find((c) => existsSync(c));
    if (!found) throw new Error('No Chrome: set CHROME');
    return found;
}
// A Chrome already listening on CDP_PORT isn't this run's: driving it would test whatever it has open.
if (await fetch(`http://127.0.0.1:${CDP_PORT}/json/version`).then(() => true, () => false)) {
    throw new Error(`Something already answers CDP on port ${CDP_PORT}: stop it, or set CDP_PORT to a free port`);
}
const profileDir = mkdtempSync(join(tmpdir(), 'una-e2e-chrome-'));
const chrome = spawn(
    chromeBinary(),
    [
        '--headless=new',
        `--remote-debugging-port=${CDP_PORT}`,
        `--user-data-dir=${profileDir}`,
        '--no-first-run',
        '--no-default-browser-check',
        '--disable-renderer-backgrounding',
        '--disable-background-timer-throttling',
        '--disable-backgrounding-occluded-windows',
        '--disable-features=PasswordLeakDetection,AutofillServerCommunication',
        '--lang=en-US',
        'about:blank',
    ],
    { stdio: 'ignore' },
);
let chromeExited = false;
chrome.on('exit', () => (chromeExited = true));
const removeProfile = () => {
    try {
        rmSync(profileDir, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
    } catch {
        // Chrome may still be writing its profile as it exits; it's in the temp directory.
    }
};
/** Asks Chrome to close (Browser.close), then kills it if it hasn't gone in three seconds. */
async function stopChrome() {
    if (!chromeExited) {
        try {
            const v = await fetch(`http://127.0.0.1:${CDP_PORT}/json/version`).then((r) => r.json());
            const browser = new WebSocket(v.webSocketDebuggerUrl);
            await new Promise((resolve, reject) => {
                browser.onopen = resolve;
                browser.onerror = reject;
            });
            browser.send(JSON.stringify({ id: 1, method: 'Browser.close' }));
        } catch {
            // Not answering: killed below.
        }
        for (let i = 0; i < 30 && !chromeExited; i++) await sleep(100);
        if (!chromeExited) chrome.kill('SIGKILL');
    }
    removeProfile();
}
// However the run ends (a check that throws, an exception): never leave its Chrome running.
process.on('exit', () => {
    if (!chromeExited) chrome.kill('SIGKILL');
    removeProfile();
});
for (const signal of ['SIGINT', 'SIGTERM']) process.on(signal, () => process.exit(130));
let version;
for (let i = 0; i < 100 && !version; i++) {
    await sleep(100);
    version = await fetch(`http://127.0.0.1:${CDP_PORT}/json/version`).then((r) => r.json()).catch(() => null);
}
if (!version) throw new Error('Chrome did not start');
const target = await (await fetch(`http://127.0.0.1:${CDP_PORT}/json/new?about:blank`, { method: 'PUT' })).json();
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((r) => (ws.onopen = r));
let seq = 0;
const waits = new Map();
const handlers = new Map();
ws.onmessage = (m) => {
    const msg = JSON.parse(m.data);
    if (msg.id && waits.has(msg.id)) {
        waits.get(msg.id)(msg);
        waits.delete(msg.id);
        return;
    }
    for (const h of handlers.get(msg.method) ?? []) h(msg.params);
};
const send = (method, params = {}) =>
    new Promise((r) => {
        const i = ++seq;
        waits.set(i, r);
        ws.send(JSON.stringify({ id: i, method, params }));
    });
const on = (method, h) => handlers.set(method, [...(handlers.get(method) ?? []), h]);
async function js(expr) {
    const r = await send('Runtime.evaluate', { expression: expr, awaitPromise: true, returnByValue: true });
    if (r.result?.exceptionDetails) throw new Error(expr.slice(0, 200) + ': ' + JSON.stringify(r.result.exceptionDetails.exception?.description ?? r.result.exceptionDetails.text));
    return r.result?.result?.value;
}
async function until(expr, ms = 5000) {
    for (const t0 = Date.now(); Date.now() - t0 < ms; await sleep(25)) if (await js(`!!(${expr})`).catch(() => false)) return true;
    return false;
}

const KEYS = { Tab: 9, Enter: 13, Escape: 27, ' ': 32, End: 35, Home: 36, ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40, F6: 117 };
const CODES = { ' ': 'Space' };
async function key(k, { shift = false } = {}) {
    const base = { key: k, code: CODES[k] ?? k, windowsVirtualKeyCode: KEYS[k], nativeVirtualKeyCode: KEYS[k], modifiers: shift ? 8 : 0 };
    const text = k === 'Enter' ? '\r' : k === ' ' ? ' ' : undefined;
    await send('Input.dispatchKeyEvent', { type: text ? 'keyDown' : 'rawKeyDown', ...base, ...(text ? { text, unmodifiedText: text } : {}) });
    await send('Input.dispatchKeyEvent', { type: 'keyUp', ...base });
    await sleep(40);
}
/** Types into the focused field, as a paste of text: what's typed isn't printed. */
const typeText = (text) => send('Input.insertText', { text });
async function clickOn(selector) {
    const r = await js(`(() => { const e = document.querySelector(${JSON.stringify(selector)}); if (!e) return null; e.scrollIntoView({ block: 'center' }); const r = e.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
    if (!r) throw new Error('nothing to click: ' + selector);
    await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: r[0], y: r[1] });
    await send('Input.dispatchMouseEvent', { type: 'mousePressed', x: r[0], y: r[1], button: 'left', clickCount: 1, buttons: 1, force: 0.5 });
    await send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: r[0], y: r[1], button: 'left', clickCount: 1 });
    await sleep(60);
}
const FOCUSED = `(() => { const e = document.activeElement; if (!e || e === document.body) return 'body';
    const name = e.getAttribute('aria-label') || e.getAttribute('name') || e.labels?.[0]?.textContent.trim() || e.textContent.trim().slice(0, 30) || e.id;
    return (e.getAttribute('role') || e.tagName.toLowerCase()) + ':' + name; })()`;
const focused = () => js(FOCUSED);
const ui = (name) => `document.querySelector('[data-ui="${name}"]')`;

const results = [];
function check(scenario, name, pass, observed) {
    const o = typeof observed === 'string' ? observed : JSON.stringify(observed);
    results.push({ scenario, check: name, pass: !!pass, observed: o });
    console.log(`${pass ? 'PASS' : 'FAIL'}  [${scenario}] ${name}: ${o}`);
}

await send('Page.enable');
await send('Network.enable');
await send('Runtime.enable');
await send('Page.bringToFront');
await send('Emulation.setFocusEmulationEnabled', { enabled: true });
// What the page refused or threw: CSP violations and uncaught errors.
await send('Page.addScriptToEvaluateOnNewDocument', {
    source: `window.__csp = []; document.addEventListener('securitypolicyviolation', (e) => window.__csp.push(e.violatedDirective + ' ' + (e.blockedURI || e.sample || '')));`,
});
const errors = [];
// The browser logs every CSP refusal, on every page the run visits.
const refusals = [];
on('Log.entryAdded', (p) => {
    if (/Content Security Policy/i.test(p.entry.text)) refusals.push(p.entry.text.slice(0, 200));
});
await send('Log.enable');
on('Runtime.exceptionThrown', (p) => errors.push(p.exceptionDetails.exception?.description ?? p.exceptionDetails.text));
on('Runtime.consoleAPICalled', (p) => {
    if (p.type === 'error') errors.push(p.args.map((a) => a.value ?? a.description).join(' '));
});
const requests = [];
on('Network.requestWillBeSent', (p) => requests.push(p.request.url));
const sockets = [];
on('Network.webSocketCreated', (p) => sockets.push(p.url));

async function viewport(width, height, mobile = width < 600) {
    await send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile });
}
async function media({ dark = false, reduce = false } = {}) {
    await send('Emulation.setEmulatedMedia', {
        features: [
            { name: 'prefers-color-scheme', value: dark ? 'dark' : 'light' },
            { name: 'prefers-reduced-motion', value: reduce ? 'reduce' : 'no-preference' },
        ],
    });
}
/** Loads `path` and waits until the app has rendered. */
async function go(path) {
    await js('window.__old = true').catch(() => {});
    requests.length = 0;
    await send('Page.navigate', { url: BASE + path });
    if (!(await until(`!window.__old && document.documentElement.dataset.ready !== undefined`, 10000))) throw new Error(`${path} did not load: ${errors.join(' | ')}`);
    await sleep(150);
}
const loadedChunks = () => js(`performance.getEntriesByType('resource').map((r) => r.name.split('/').pop())`);
async function shot(name) {
    if (!SHOTS) return;
    mkdirSync(SHOTS, { recursive: true });
    await sleep(350);
    const { result } = await send('Page.captureScreenshot', { format: 'png', captureBeyondViewport: false });
    writeFileSync(join(SHOTS, name + '.png'), Buffer.from(result.data, 'base64'));
}
async function signInAs(account, { code = false } = {}) {
    await go('/sign-in');
    await until(`document.querySelector('input[name=email]')`);
    await js(`document.querySelector('input[name=email]').focus()`);
    await typeText(account.email);
    await js(`document.querySelector('input[name=password]').focus()`);
    await typeText(account.password);
    await key('Enter');
    if (code) {
        if (!(await until(`document.querySelector('input[name=code]')`))) throw new Error('no code field');
        await js(`document.querySelector('input[name=code]').focus()`);
        await typeText(await nextCode(account));
        await key('Enter');
    }
    if (!(await until(`${ui('member-home')}`, 8000))) throw new Error('sign-in did not reach the member home: ' + (await js(`document.body.innerText.slice(0, 300)`)));
}
async function clearSession() {
    await send('Network.clearBrowserCookies');
}

await viewport(1280, 800);
await media();

// ---------- Guest ----------
{
    const s = 'guest';
    await clearSession();
    await go('/');
    const home = await js(`!!${ui('guest-home')} && ${ui('sign-in-link')}?.textContent.trim()`);
    check(s, 'a guest sees the guest home and a sign-in link', home === words['menu.sign_in'], home);
    const me = requests.filter((u) => u.endsWith('/api/v1/me'));
    check(s, 'a guest asks for no /me: there is no session cookie', me.length === 0, `${me.length} requests`);
    const chunks = await loadedChunks();
    check(s, 'the first load has no Studio chunk and no UI SDK chunk', !chunks.includes(STUDIO_CHUNK) && !chunks.some((c) => UI_CHUNKS.includes(c)), chunks.filter((c) => c.endsWith('.js')).join(', '));
    const lang = await js(`[document.documentElement.lang, document.documentElement.dir]`);
    check(s, 'lang and dir come from the catalog', lang[0] === 'en' && lang[1] === 'ltr', lang);
    await shot('guest-home-1280-light');
    const homeTitle = await js('document.title');
    check(s, "the guest home's title is the site's name", homeTitle === originalName, homeTitle);

    // The skip link: the first Tab, and Enter moves focus to the page, so the next Tab is inside it.
    await key('Tab');
    const skip = await focused();
    await key('Enter');
    const onMain = await js(`document.activeElement?.id ?? null`);
    await key('Tab');
    const inside = await js(`!!document.activeElement?.closest('main')`);
    check(s, 'the skip link is the first Tab; Enter focuses the page, and the next Tab lands inside it', skip.includes(words['web.skip']) && onMain === 'main' && inside, { skip, onMain, next: await focused() });

    // The display popover, by keyboard: focus goes in, Escape gives it back to the button.
    await js(`${ui('popover-trigger')}.focus()`);
    await key('Enter');
    const inPopover = await until(`document.activeElement?.closest('[data-ui="popover"]')`, 5000);
    const popFocus = await focused();
    await key('Escape');
    await until(`!document.querySelector('[data-ui="popover"]')`);
    const popBack = await js(`document.activeElement === ${ui('popover-trigger')}`);
    check(s, 'Enter opens the display popover with focus inside; Escape closes it and focus goes back to its button', inPopover && popBack, { inside: popFocus, back: await focused() });

    await go('/studio');
    await until(ui('studio-sign-in'));
    const gate = await js(`${ui('studio-sign-in')}?.getAttribute('href')`);
    check(s, '/studio asks a guest to sign in, and comes back after', gate === '/sign-in?next=%2Fstudio', gate);
    const after = await loadedChunks();
    check(s, '/studio loads no Studio chunk for a guest', !after.includes(STUDIO_CHUNK), after.filter((c) => c.startsWith('studio')).join(', ') || 'none');

    await go('/no-such-page');
    const nf = await until(ui('not-found'));
    check(s, 'an unknown path shows the not-found page', nf, await js(`document.querySelector('h1')?.textContent`));
    const nfTitle = await js('document.title');
    check(s, 'and names it in the title', nfTitle === `${words['web.not_found.title']} · ${originalName}`, nfTitle);

    // Wrong password: the problem is worded from the catalog by its code.
    await go('/sign-in');
    const signInTitle = await js('document.title');
    check(s, 'the sign-in page names itself in the title', signInTitle === `${words['page.sign_in']} · ${originalName}`, signInTitle);
    await js(`document.querySelector('input[name=email]').focus()`);
    await typeText(member.email);
    await js(`document.querySelector('input[name=password]').focus()`);
    await typeText('not the password');
    await key('Enter');
    await until(ui('form-error'));
    const wrong = await js(`${ui('form-error')}?.textContent.trim()`);
    check(s, 'a wrong password shows problem.invalid_credentials from the catalog', wrong === words['problem.invalid_credentials'], wrong);
}

// ---------- Member: sign in, home, the menu, the profile switcher, sign out ----------
{
    const s = 'member';
    await clearSession();
    await signInAs(member);
    const who = await js(`${ui('who')}?.textContent`);
    check(s, 'signing in reaches the member home, which says who you are', who === 'Mira Member', who);
    const cookies = await js(`document.cookie.split('; ').map((c) => c.split('=')[0])`);
    check(s, 'the session cookie is HttpOnly: script sees only una_csrf', cookies.includes('una_csrf') && !cookies.includes('una_session'), cookies);
    const live = await until(`${ui('live')}?.textContent === 'Connected'`, 8000);
    check(s, 'the realtime socket says hello and gets a sync frame', live, { text: await js(`${ui('live')}?.textContent`), sockets });
    check(s, 'it is the API socket on the same origin', sockets.some((u) => u === BASE.replace('http', 'ws') + '/api/v1/realtime'), sockets);
    const studioLink = await js(`!!${ui('nav-studio')}`);
    check(s, 'a member without Studio permissions sees no Studio link', !studioLink, studioLink);

    // The account menu, by keyboard.
    await js(`${ui('menu-trigger')}.focus()`);
    await key('Enter');
    const opened = await until(`document.querySelector('[role=menu]') && document.activeElement?.getAttribute('role')?.startsWith('menuitem')`, 5000);
    const items = await js(`[...document.querySelectorAll('[role=menu] [role^=menuitem]')].map((e) => e.getAttribute('role') + ':' + e.textContent.trim())`);
    check(s, 'Enter on the account button loads and opens the menu, focus on its first item', opened, { focus: await focused(), items });
    const trig = await js(`(() => { const t = ${ui('menu-trigger')}; return [t.getAttribute('aria-haspopup'), t.getAttribute('aria-expanded')]; })()`);
    check(s, 'the button says it opens a menu, and that it is open', trig[0] === 'menu' && trig[1] === 'true', trig);
    const first = await focused();
    await key('ArrowDown');
    const second = await focused();
    await key('End');
    const last = await focused();
    await key('Home');
    const home = await focused();
    check(s, 'ArrowDown, End and Home move through the items', second !== first && last.includes('Sign out') && home === first, [first, second, last, home]);
    await key('ArrowUp');
    const wrapped = await focused();
    check(s, 'ArrowUp from the first item wraps to the last', wrapped.includes('Sign out'), wrapped);
    await key('Escape');
    await until(`!document.querySelector('[role=menu]')`);
    const back = await js(`document.activeElement === ${ui('menu-trigger')}`);
    check(s, 'Escape closes the menu and gives focus back to its button', back, await focused());

    if (memberProfiles > 1) {
        const radios = items.filter((i) => i.startsWith('menuitemradio'));
        check(s, 'the menu lists the profiles to act as, as radio items', radios.length === 2, radios);
        await key('Enter');
        await until(`document.querySelector('[role=menu]')`);
        const checked = await js(`[...document.querySelectorAll('[role=menuitemradio]')].map((e) => e.getAttribute('aria-checked'))`);
        await key('ArrowDown');
        await key(' ');
        const switched = await until(`${ui('who')}?.textContent === 'Mira Studio Co'`, 5000);
        check(s, 'choosing the other profile switches the session to it', switched, { before: checked, who: await js(`${ui('who')}?.textContent`) });
        await key('Escape');
        const list = await js(`[...document.querySelectorAll('[data-ui="profiles"] li')].length`);
        check(s, 'the home lists both profiles', list === 2, list);
    }

    // The home's own switch: focus ends on the heading that names who you are now, not on the body.
    if (memberProfiles > 1) {
        await js(`document.querySelector('[data-ui="profiles"] button').focus()`);
        await key('Enter');
        const back = await until(`${ui('who')}?.textContent === 'Mira Member'`, 5000);
        const at = await js(`document.activeElement === ${ui('who')}`);
        check(s, "the home's switch button switches back, and focus moves to the heading", back && at, await focused());
    }

    // Before the menu's chunk has loaded, ArrowDown and ArrowUp on its button open it, focus on the first item or the last.
    for (const [arrow, want] of [
        ['ArrowDown', (f, list) => f === list[0]],
        ['ArrowUp', (f) => f.includes('Sign out')],
    ]) {
        await go('/');
        await js(`${ui('menu-trigger')}.focus()`);
        await key(arrow);
        const opened = await until(`document.querySelector('[role=menu]') && document.activeElement?.getAttribute('role')?.startsWith('menuitem')`, 5000);
        const f = await focused();
        const list = await js(`[...document.querySelectorAll('[role=menu] [role^=menuitem]')].map((e) => e.getAttribute('role') + ':' + e.textContent.trim())`);
        check(s, `${arrow} on the account button, before its chunk loads, opens the menu at the ${arrow === 'ArrowDown' ? 'first' : 'last'} item`, opened && want(f, list), { focus: f });
        await key('Escape');
        await until(`!document.querySelector('[role=menu]')`);
    }

    // Sign out from the menu.
    await js(`${ui('menu-trigger')}.focus()`);
    await key('ArrowUp');
    await until(`document.activeElement?.textContent.includes('Sign out')`);
    await key('Enter');
    const out = await until(`${ui('guest-home')}`, 5000);
    const gone = await js(`document.cookie.includes('una_csrf=')`);
    check(s, 'Sign out ends the session: the guest home, no CSRF cookie', out && !gone, { cookie: gone });
    const toast = await until(`${ui('toast')}?.textContent.includes('Signed out')`, 4000);
    check(s, 'a toast says so', toast, await js(`${ui('toast')}?.textContent ?? null`));
    // UI SDK's announcer: a polite and an assertive live region of the page's, which a toast's words go into.
    const said = await until(`[...document.querySelectorAll('body > [aria-live=polite]')].some((e) => e.textContent.includes('Signed out'))`, 2000);
    const regions = await js(`[...document.querySelectorAll('body > [aria-live]')].map((e) => e.getAttribute('aria-live') + ':' + e.textContent)`);
    check(s, 'the toast is announced through a polite live region, and an assertive one is there for errors', said && regions.some((r) => r.startsWith('assertive:')), regions);
    await js(`document.querySelector('[data-ui="guest-home"] a').focus()`);
    const from = await focused();
    await key('F6');
    const intoRegion = await until(`document.activeElement?.closest('.ui-toasts')`, 2000);
    const regionFocus = await focused();
    await key('F6');
    const backTo = await focused();
    check(s, 'F6 moves focus into the toast region, and F6 again back where it was', intoRegion && backTo === from, { from, inside: regionFocus, back: backTo });
    await js(`document.querySelector('a[href="/studio"]') === null`);
}

// ---------- A member without Studio permissions at /studio ----------
{
    const s = 'studio-denied';
    await signInAs(member);
    await go('/studio');
    await until(ui('not-found'));
    const text = await js(`document.querySelector('h1')?.textContent`);
    const chunks = await loadedChunks();
    check(s, 'a member without access is told so, and loads no Studio code', text === "Studio isn't open to you" && !chunks.includes(STUDIO_CHUNK), text);
    await clearSession();
}

// ---------- Another tab signs in as someone else: this one finds out on its next write ----------
{
    const s = 'two-tabs';
    await clearSession();
    await signInAs(member);
    for (const c of await webCookies(other)) await send('Network.setCookie', { name: c.name, value: c.value, url: BASE, path: '/', httpOnly: c.httpOnly, sameSite: 'Lax' });
    // A write with the token this tab holds, the old session's: refused, and the page asks who is signed in now.
    await js(`document.querySelector('[data-ui="profiles"] button')?.focus()`);
    await key('Enter');
    const now = await until(`${ui('who')}?.textContent === 'Yuri Other'`, 6000);
    const said = await js(`${ui('toast')}?.textContent ?? null`);
    check(s, 'a write refused csrf_failed shows who is signed in now, and says why the write failed', now && said?.includes(words['problem.csrf_failed']), { who: await js(`${ui('who')}?.textContent`), toast: said });
    await clearSession();
}

// ---------- /me failing at boot (a restart): not taken for a guest ----------
{
    const s = 'me-unknown';
    await signInAs(admin, { code: true });
    let failing = true;
    on('Fetch.requestPaused', (p) => {
        if (failing && p.request.url.endsWith('/api/v1/me')) {
            void send('Fetch.fulfillRequest', { requestId: p.requestId, responseCode: 503, responseHeaders: [{ name: 'content-type', value: 'application/problem+json' }], body: Buffer.from('{"code":"overloaded"}').toString('base64') });
        } else void send('Fetch.continueRequest', { requestId: p.requestId });
    });
    await send('Fetch.enable', { patterns: [{ urlPattern: '*/api/v1/me' }] });
    await go('/studio');
    const shown = await until(ui('me-unknown'), 5000);
    const page = await js(`[document.querySelector('h1')?.textContent, !!${ui('me-retry')}, !!${ui('sign-in-link')}]`);
    check(s, "/me answering 503 at boot: Studio says it couldn't check, not that an admin has no access; the bar offers to try again, not to sign in", shown && page[0] === words['web.session.unknown.title'] && page[1] && !page[2], page);
    failing = false;
    await clickOn(`[data-ui="me-unknown"] button`);
    const studio = await until(ui('studio'), 8000);
    check(s, 'Try again asks /me again, and Studio opens', studio, await js(`document.querySelector('h1')?.textContent`));
    await send('Fetch.disable');
    await clearSession();
}

// ---------- Admin: two-factor sign-in, Studio, tabs, the confirm dialog ----------
{
    const s = 'admin';
    await go('/sign-in');
    await shot('sign-in-1280-light');
    await signInAs(admin, { code: true });
    check(s, 'an admin signs in with the authenticator code', true, await js(`${ui('who')}?.textContent`));
    await shot('home-1280-light');
    const link = await js(`!!${ui('nav-studio')}`);
    check(s, 'Studio shows in the bar for an admin', link, link);
    await clickOn('[data-ui="nav-studio"]');
    await until(ui('studio'), 8000);
    const areas = await js(`[...document.querySelectorAll('[data-ui="studio-area"]')].map((a) => a.textContent)`);
    const chunks = await loadedChunks();
    check(s, 'Studio loads as its own chunk and lists the admin areas', chunks.includes(STUDIO_CHUNK) && areas.length === 10, { chunk: STUDIO_CHUNK, areas });
    await shot('studio-1280-light');
    await clickOn('[data-ui="studio-area"][href="/studio/accounts"]');
    await until(`document.querySelector('main h1')?.textContent === ${JSON.stringify(words['web.studio.area.accounts'])}`, 5000);
    await until(`document.activeElement?.tagName === 'H1'`, 2000);
    const moved = await js(`[document.activeElement?.tagName, document.activeElement?.textContent, document.title]`);
    check(s, "a rail link moves focus to the new page's heading and names it in the title", moved[0] === 'H1' && moved[1] === words['web.studio.area.accounts'] && moved[2] === `${words['web.studio.area.accounts']} · ${originalName}`, moved);

    // The people search: two characters at least (GET /search/profiles takes 2 to 200), arrows, Enter, Escape.
    const search = () => requests.filter((u) => u.includes('/api/v1/search/profiles')).length;
    await until(ui('combobox-input'), 8000);
    await js(`${ui('combobox-input')}.focus()`);
    requests.length = 0;
    await typeText('a');
    await sleep(450);
    const one = await js(`[${ui('combobox-empty')}?.textContent ?? null, ${ui('combobox-status')}?.textContent ?? null]`);
    check(s, 'combobox: one character sends no search and says what to type', search() === 0 && one[0] === words['web.search.prompt'] && one[1] !== words['web.search.failed'], { requests: search(), empty: one[0], status: one[1] });
    await typeText('da');
    const listed = await until(`document.querySelectorAll('[data-ui="combobox-list"] [role=option]').length > 0`, 6000);
    const options = await js(`[...document.querySelectorAll('[data-ui="combobox-list"] [role=option]')].map((o) => o.textContent)`);
    check(s, 'combobox: "ada" lists people, and says how many', listed && search() >= 1 && (await js(`${ui('combobox-status')}?.textContent`)) !== words['web.search.failed'], { options, status: await js(`${ui('combobox-status')}?.textContent`) });
    // An option's label is its first span; its hint (the handle) follows in a <small>.
    const first = await js(`(() => { const i = ${ui('combobox-input')}; const id = i.getAttribute('aria-activedescendant'); const o = id && document.getElementById(id); return [i.getAttribute('aria-expanded'), o?.getAttribute('role'), o?.querySelector('span')?.textContent ?? null]; })()`);
    await key('ArrowDown');
    const second = await js(`(() => { const i = ${ui('combobox-input')}; const o = document.getElementById(i.getAttribute('aria-activedescendant') ?? ''); return o?.querySelector('span')?.textContent ?? null; })()`);
    check(s, 'combobox: focus stays in the input, aria-activedescendant names the highlighted option and ArrowDown moves it', first[0] === 'true' && first[1] === 'option' && (options.length < 2 || second !== first[2]) && (await js(`document.activeElement === ${ui('combobox-input')}`)), { first, second });
    await key('Enter');
    const chose = await until(`document.querySelector('[data-ui="studio-main"], .studio-main')?.textContent.includes(${JSON.stringify(words['web.studio.accounts.chosen'].split('{')[0])})`, 3000);
    const value = await js(`[${ui('combobox-input')}.value, ${ui('combobox-input')}.getAttribute('aria-expanded')]`);
    check(s, 'combobox: Enter chooses the highlighted person, puts their name in the field and closes the list', chose && value[0] === second && value[1] === 'false', value);
    await js(`${ui('combobox-input')}.select()`);
    await typeText('zzqqxxnobody');
    const none = await until(`${ui('combobox-empty')}?.textContent === ${JSON.stringify(fill('web.search.empty', { query: 'zzqqxxnobody' }))}`, 6000);
    check(s, 'combobox: a query nobody matches says so, with the query', none, await js(`${ui('combobox-empty')}?.textContent ?? null`));
    await key('Escape');
    await until(`${ui('combobox-input')}.getAttribute('aria-expanded') === 'false'`, 2000);
    const restored = await js(`${ui('combobox-input')}.value`);
    check(s, 'combobox: Escape closes the list and puts back the chosen name', restored === second, restored);

    await go('/studio/settings');
    await until(`document.querySelector('[role=tab]') && ${ui('site-form')}`, 8000);
    const tabs = await js(`[...document.querySelectorAll('[role=tab]')].map((t) => t.textContent + ':' + t.getAttribute('aria-selected'))`);
    const list = await js(`document.querySelector('[role=tablist]')?.getAttribute('aria-label')`);
    check(s, 'the settings tabs are a named tablist with the first selected', tabs.length === 3 && tabs[0].endsWith(':true') && list === 'Settings', { list, tabs });
    await js(`document.querySelector('[role=tab][aria-selected=true]').focus()`);
    await key('ArrowRight');
    const right = await js(`[document.activeElement.textContent, document.activeElement.getAttribute('aria-selected')]`);
    await key('End');
    const end = await js(`document.activeElement.textContent`);
    await key('Home');
    const home = await js(`document.activeElement.textContent`);
    await key('ArrowLeft');
    const wrap = await js(`document.activeElement.textContent`);
    check(s, 'tabs: ArrowRight selects the next, End the last, Home the first, ArrowLeft wraps', right[0] === 'Email' && right[1] === 'true' && end === 'Roles' && home === 'Site' && wrap === 'Roles', { right, end, home, wrap });
    await key('Home');
    await key('Tab');
    const into = await focused();
    const inPanel = await js(`(() => { const p = document.activeElement?.closest('[role=tabpanel]'); return !!p && !p.hidden; })()`);
    check(s, 'Tab from the selected tab goes into its panel', inPanel, into);
    const panels = await js(`[...document.querySelectorAll('[role=tabpanel]')].filter((p) => !p.hidden).length`);
    check(s, 'one panel shows', panels === 1, panels);

    // An admin change: the confirm dialog, then the write again.
    const newName = `Frame test ${tag}`;
    await js(`(() => { const i = document.querySelector('[data-ui="site-form"] input[name=name]'); i.focus(); i.select(); })()`);
    await typeText(newName);
    await js(`document.querySelector('[data-ui="site-save"]').focus()`);
    await key('Enter');
    const asked = await until(`${ui('prompt')} && document.querySelector('[role=dialog]')`, 6000);
    // UI SDK makes the page behind inert a moment after the dialog shows: wait for it, then say what was found.
    const inert = await until(`document.querySelector('header.bar')?.closest('[inert]') && document.querySelector('main')?.closest('[inert]') && !document.querySelector('[role=dialog]').closest('[inert]')`, 3000);
    const dialog = await js(`(() => { const d = document.querySelector('[role=dialog]'); return { modal: d.getAttribute('aria-modal'), title: document.getElementById(d.getAttribute('aria-labelledby'))?.textContent, barInert: !!document.querySelector('header.bar')?.closest('[inert]'), mainInert: !!document.querySelector('main')?.closest('[inert]'), dialogInert: !!d.closest('[inert]') }; })()`);
    await until(`document.activeElement?.getAttribute('name') === 'password'`);
    check(s, 'an admin write that needs confirming opens the confirm dialog, focus on the password', asked && dialog.modal === 'true' && (await focused()).includes('password'), { dialog, focus: await focused() });
    check(s, 'the page behind the dialog is inert, and the dialog is not', inert && dialog.barInert && dialog.mainInert && !dialog.dialogInert, dialog);
    await shot('confirm-1280-light');
    const order = [await focused()];
    for (let i = 0; i < 5; i++) {
        await key('Tab');
        order.push(await focused());
    }
    check(s, 'Tab stays inside the dialog and wraps', order.every((f) => !f.includes('Studio')) && order.slice(1).includes(order[0]), order.join(' → '));
    await clickOn('header.bar');
    const stillOpen = await js(`!!document.querySelector('[role=dialog]')`);
    check(s, 'a press outside does not dismiss it (what was typed stays)', stillOpen, stillOpen);
    await js(`document.querySelector('[role=dialog] input[name=password]').focus()`);
    await key('Escape');
    await until(`!document.querySelector('[role=dialog]')`);
    const after = await js(`[document.activeElement?.dataset.ui, document.querySelector('[data-ui="site-form"] .form-error')?.textContent ?? null, document.querySelector('[data-ui="site-form"] input[name=name]').value]`);
    check(s, 'Escape gives up: focus back on Save, nothing shown as an error, the form as it was', after[0] === 'site-save' && after[1] === null && after[2] === newName, after);
    const unchanged = (await api('GET', '/branding')).name;
    check(s, 'nothing was saved', unchanged === originalName, unchanged);

    await key('Enter');
    await until(`document.activeElement?.getAttribute('name') === 'password'`, 6000);
    await typeText('wrong password');
    await js(`document.querySelector('[role=dialog] input[name=code]').focus()`);
    await typeText('000000');
    await key('Enter');
    await until(`document.querySelector('[role=dialog] .form-error')`);
    const refused = await js(`document.querySelector('[role=dialog] .form-error')?.textContent ?? null`);
    check(s, 'a wrong password is refused inside the dialog, in the catalog\'s words, and it stays open', refused === words['problem.invalid_credentials'] && (await js(`!!document.querySelector('[role=dialog]')`)), refused);
    await js(`(() => { const i = document.querySelector('[role=dialog] input[name=password]'); i.focus(); i.select(); })()`);
    await typeText(admin.password);
    await js(`(() => { const i = document.querySelector('[role=dialog] input[name=code]'); i.focus(); i.select(); })()`);
    await typeText(await nextCode(admin));
    await key('Enter');
    const saved = await until(`!document.querySelector('[role=dialog]') && ${ui('toast')}?.textContent.includes('Saved')`, 8000);
    const name = (await api('GET', '/branding')).name;
    check(s, 'confirmed, the write is sent again and saved', saved && name === newName, { name, toast: await js(`${ui('toast')}?.textContent ?? null`) });
    const bar = await js(`document.querySelector('.brand-name')?.textContent`);
    check(s, 'the bar shows the new name', bar === newName, bar);
    await api('POST', '/me/confirm', { password: admin.password, code: await nextCode(admin) }, admin.token);
    await api('PUT', '/admin/settings/site', { ...(await api('GET', '/admin/settings', undefined, admin.token)).find((g) => g.key === 'site').value, name: originalName }, admin.token);
}

// ---------- 320 px wide (WCAG 1.4.10): no page scrolls sideways ----------
{
    const s = 'reflow';
    await viewport(320, 700);
    const wide = [];
    const pages = ['/', '/sign-in', '/no-such-page', '/studio', '/studio/accounts', '/studio/roles', '/studio/settings', '/studio/languages', '/studio/pages', '/studio/modules', '/studio/agents', '/studio/audit'];
    for (const path of pages) {
        await go(path);
        if (path.startsWith('/studio')) await until(`${ui('studio')} && !document.querySelector('[aria-busy=true]')`, 8000);
        await sleep(150);
        const r = await js(`[document.documentElement.scrollWidth, document.documentElement.clientWidth]`);
        if (r[0] > r[1]) wide.push(`${path}: ${r[0]} > ${r[1]}`);
    }
    check(s, `none of ${pages.length} pages scrolls sideways at 320 px`, wide.length === 0, wide.length ? wide : 'all fit');
    await viewport(1280, 800);
}

// ---------- Right to left ----------
{
    const s = 'rtl';
    await go('/studio/settings');
    await until(`document.querySelector('[role=tab]')`, 8000);
    await js(`document.documentElement.dir = 'rtl'`);
    await sleep(100);
    const sides = await js(`(() => { const r = document.querySelector('.studio-rail').getBoundingClientRect(); const m = document.querySelector('.studio-main').getBoundingClientRect(); return [Math.round(r.left), Math.round(m.left)]; })()`);
    check(s, 'the rail sits at the inline start: the right', sides[0] > sides[1], sides);
    await js(`document.querySelector('[role=tab][aria-selected=true]').focus()`);
    await key('ArrowLeft');
    const next = await js(`document.activeElement.textContent`);
    check(s, 'tabs: ArrowLeft selects the next tab in right-to-left text', next === 'Email', next);
    await key('ArrowRight');
    await js(`${ui('menu-trigger')}.focus()`);
    await key('Enter');
    await until(`document.querySelector('[role=menu]')`);
    await sleep(250);
    const menu = await js(`(() => { const m = document.querySelector('[role=menu]').getBoundingClientRect(); const t = ${ui('menu-trigger')}.getBoundingClientRect(); return [Math.round(m.left), Math.round(t.left), Math.round(m.right), Math.round(t.right)]; })()`);
    check(s, 'the account menu lines up with its button at the inline end (left)', Math.abs(menu[0] - menu[1]) <= 2, menu);
    await key('Escape');
    await shot('studio-1280-rtl');
    await js(`document.documentElement.dir = 'ltr'`);
}

// ---------- Russian, and its plurals ----------
{
    const s = 'russian';
    await go('/');
    await clickOn('[data-ui="popover-trigger"]');
    await until(`${ui('language')}`, 5000);
    const opts = await js(`[...${ui('language')}.options].map((o) => o.value)`);
    await js(`(() => { const s = ${ui('language')}; s.value = 'ru'; s.dispatchEvent(new Event('change', { bubbles: true })); })()`);
    const ru = await until(`document.documentElement.lang === 'ru' && ${ui('member-home')}?.textContent.includes('Вы вошли как')`, 6000);
    check(s, 'choosing Russian in the display popover shows the app in Russian', ru, { languages: opts, lang: await js('document.documentElement.lang') });
    await key('Escape');
    const unread = await js(`[...document.querySelectorAll('.facts dd')].map((d) => d.textContent).find((t) => t.includes('непрочитан'))`);
    check(s, 'plurals use Russian rules: 0 непрочитанных', unread === '0 непрочитанных', unread);
    const me = await api('GET', '/me', undefined, admin.token);
    check(s, "and it is the account's language now", me.account.locale === 'ru', me.account.locale);
    await api('PATCH', '/me', { locale: 'en' }, admin.token);
}

// ---------- Dark mode ----------
{
    const s = 'dark';
    await media({ dark: true });
    await go('/');
    const bg = await js(`getComputedStyle(document.body).backgroundColor`);
    check(s, "the system's dark scheme gives the dark tokens", bg === 'rgb(15, 16, 20)', bg);
    await clickOn('[data-ui="popover-trigger"]');
    await until(`document.querySelector('input[name=theme][value=light]')`, 5000);
    await clickOn('input[name=theme][value=light]');
    const light = await js(`[document.documentElement.dataset.theme, getComputedStyle(document.body).backgroundColor]`);
    check(s, 'choosing Light wins over the system', light[0] === 'light' && light[1] === 'rgb(247, 247, 248)', light);
    await go('/');
    const kept = await js(`[document.documentElement.dataset.theme, getComputedStyle(document.body).backgroundColor, window.__csp]`);
    check(s, 'the choice is kept, set before paint by the inline script the CSP allows by hash', kept[0] === 'light' && kept[1] === 'rgb(247, 247, 248)' && kept[2].length === 0, kept);
    await js(`localStorage.removeItem('una.theme')`);
}

// ---------- Screenshots: dark and phone width ----------
if (SHOTS) {
    await media({ dark: true });
    await go('/');
    await shot('home-1280-dark');
    await go('/studio');
    await until(ui('studio'), 8000);
    await shot('studio-1280-dark');
    for (const dark of [false, true]) {
        await media({ dark });
        await viewport(390, 844);
        await go('/');
        await shot(`home-390-${dark ? 'dark' : 'light'}`);
        await go('/studio');
        await until(ui('studio'), 8000);
        await shot(`studio-390-${dark ? 'dark' : 'light'}`);
        await viewport(1280, 800);
    }
}

// ---------- Reduced motion ----------
{
    const s = 'motion';
    for (const reduce of [false, true]) {
        await media({ reduce });
        await go('/');
        await js(`${ui('menu-trigger')}.focus()`);
        await key('Enter');
        await until(`document.querySelector('[role=menu]')`);
        const t = await js(`getComputedStyle(document.querySelector('[data-ui="menu"]')).transitionDuration`);
        const root = await js(`getComputedStyle(document.documentElement).getPropertyValue('--dur').trim()`);
        check(s, reduce ? 'reduced motion: the menu has no transition, the duration tokens are 0' : 'full motion: the menu transitions', reduce ? t.split(',').every((d) => d.trim() === '0s') && /^0m?s$/.test(root) : t.split(',').some((d) => d.trim() !== '0s'), { transitionDuration: t, '--dur': root });
        await key('Escape');
    }
    await media();
}

// ---------- The confirm dialog and the sign-in page, for the screenshots at other sizes ----------
if (SHOTS) {
    for (const [width, height, dark] of [
        [1280, 800, true],
        [390, 844, false],
        [390, 844, true],
    ]) {
        await media({ dark });
        await viewport(width, height);
        // A fresh session: the last confirmation holds for ten minutes, so sign in again to be asked.
        await clearSession();
        await signInAs(admin, { code: true });
        await go('/studio/settings');
        await until(ui('site-form'), 8000);
        await js(`document.querySelector('[data-ui="site-save"]').focus()`);
        await key('Enter');
        await until(`${ui('prompt')}`, 6000);
        await shot(`confirm-${width}-${dark ? 'dark' : 'light'}`);
        await key('Escape');
        await clearSession();
        await go('/sign-in');
        await shot(`sign-in-${width}-${dark ? 'dark' : 'light'}`);
    }
    await viewport(1280, 800);
    await media();
}

// ---------- Nothing refused, nothing thrown ----------
{
    check('page', 'no CSP refusals on any page', refusals.length === 0, refusals.slice(0, 5));
    check('page', 'no uncaught errors in any page', errors.length === 0, errors.slice(0, 5));
}

const failed = results.filter((r) => !r.pass);
console.log(`\n${results.length - failed.length} of ${results.length} checks passed`);
if (JSON_OUT) writeFileSync(JSON_OUT, JSON.stringify({ base: BASE, chrome: version.Browser, results }, null, 2) + '\n');
ws.close();
await stopChrome();
process.exit(failed.length ? 1 : 0);
