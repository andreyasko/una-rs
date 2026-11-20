// Drives the spike's /ui route (UI SDK behind src/ui/) with the keyboard and the mouse in headless Chrome
// over the DevTools protocol, and prints each check as PASS or FAIL with what was observed; rows that only
// record behaviour (OBSERVED) are not counted as checks.
// It finds parts by ARIA roles and by the `data-ui` attributes the wrappers in src/ui/ set, never by the
// library's own attributes, so it checks the wrappers' contract whatever library is underneath.
//   node a11y.mjs [--json out.json]
// Chrome must be listening: --headless=new --remote-debugging-port=9333 --disable-renderer-backgrounding
//   --disable-background-timer-throttling --disable-backgrounding-occluded-windows
// (without the last three, headless Chrome sometimes stops a page's frames for a second or more, and checks that
// wait for a transition or a frame fail at random).
// The app is served by `npx vite preview --port 8150` from web-router (BASE to change it). /api/v1/search/profiles
// is answered here from fixtures, so no una-rs is needed: 'slow' takes 900 ms, 'err' answers 500.
import fs from 'node:fs';

const BASE = process.env.BASE ?? 'http://localhost:8150';
const PEOPLE = [
    ['p1', 'Anna Petrova', 'anna'], ['p2', 'Andrey Ivanov', 'andrey'], ['p3', 'Hannah Lee', 'hannah'],
    ['p4', 'Joanna Smith', 'jo'], ['p5', 'Zoë Martin', 'zoe'], ['p6', 'Ivan Anokhin', null], ['p7', 'Slow Poke', 'slow'],
].map(([id, display_name, handle]) => ({ id, kind: 'person', display_name, handle, about: '', status: 'active', avatar: null, cover: null, created_at: '2026-01-01T00:00:00Z', featured: false, visible_to: 'public', restricted: true }));
const fold = (s) => s.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();

const tab = await (await fetch('http://127.0.0.1:9333/json/new?about:blank', { method: 'PUT' })).json();
const ws = new WebSocket(tab.webSocketDebuggerUrl);
await new Promise((r) => (ws.onopen = r));
let seq = 0;
const waits = new Map();
const handlers = new Map();
ws.onmessage = (m) => {
    const msg = JSON.parse(m.data);
    if (msg.id && waits.has(msg.id)) { waits.get(msg.id)(msg); waits.delete(msg.id); return; }
    for (const h of handlers.get(msg.method) ?? []) h(msg.params);
};
const send = (method, params = {}) => new Promise((r) => { const i = ++seq; waits.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });
const on = (method, h) => handlers.set(method, [...(handlers.get(method) ?? []), h]);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function js(expr) {
    const r = await send('Runtime.evaluate', { expression: expr, awaitPromise: true, returnByValue: true });
    if (r.result?.exceptionDetails) throw new Error(expr + ': ' + JSON.stringify(r.result.exceptionDetails.exception?.description));
    return r.result?.result?.value;
}
async function until(expr, ms = 3000) {
    for (const t0 = Date.now(); Date.now() - t0 < ms; await sleep(20)) if (await js(`!!(${expr})`)) return true;
    return false;
}

// The API, answered from fixtures. Requests and cancellations are counted.
const api = { requests: [], canceled: 0 };
on('Fetch.requestPaused', async (p) => {
    const url = new URL(p.request.url);
    const q = url.searchParams.get('q') ?? '';
    api.requests.push(q);
    const delay = q.includes('slow') ? 900 : 120;
    await sleep(delay);
    const fail = q === 'err';
    const body = fail ? { type: 'about:blank', status: 500, code: 'internal' } : PEOPLE.filter((x) => fold(x.display_name).includes(fold(q)) || (x.handle && x.handle.startsWith(fold(q))));
    await send('Fetch.fulfillRequest', {
        requestId: p.requestId, responseCode: fail ? 500 : 200,
        responseHeaders: [{ name: 'content-type', value: fail ? 'application/problem+json' : 'application/json' }],
        body: Buffer.from(JSON.stringify(body)).toString('base64'),
    });
});
on('Network.loadingFailed', (p) => { if (p.canceled) api.canceled++; });

const KEYS = { Tab: 9, Enter: 13, Escape: 27, ' ': 32, End: 35, Home: 36, ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40, Backspace: 8 };
const CODES = { ' ': 'Space' };
async function key(k, { shift = false } = {}) {
    const base = { key: k, code: CODES[k] ?? k, windowsVirtualKeyCode: KEYS[k], nativeVirtualKeyCode: KEYS[k], modifiers: shift ? 8 : 0 };
    const text = k === 'Enter' ? '\r' : k === ' ' ? ' ' : undefined;
    await send('Input.dispatchKeyEvent', { type: text ? 'keyDown' : 'rawKeyDown', ...base, ...(text ? { text, unmodifiedText: text } : {}) });
    await send('Input.dispatchKeyEvent', { type: 'keyUp', ...base });
    await sleep(30);
}
async function type(s, gapMs = 0) {
    for (const [n, ch] of [...s].entries()) {
        if (n && gapMs) await sleep(gapMs);
        const code = 'Key' + ch.toUpperCase();
        await send('Input.dispatchKeyEvent', { type: 'keyDown', key: ch, code, text: ch, unmodifiedText: ch, windowsVirtualKeyCode: ch.toUpperCase().charCodeAt(0) });
        await send('Input.dispatchKeyEvent', { type: 'keyUp', key: ch, code, windowsVirtualKeyCode: ch.toUpperCase().charCodeAt(0) });
    }
    await sleep(20);
}
// A press from the protocol has no pressure, which pages (UI SDK among them) take for a screen reader's virtual
// click; `mouse: true` gives it a mouse's pressure while the button is down, as a real mouse press has.
async function clickAt(x, y, { mouse = false } = {}) {
    const force = mouse ? { force: 0.5 } : {};
    await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y });
    await send('Input.dispatchMouseEvent', { type: 'mousePressed', x, y, button: 'left', clickCount: 1, buttons: 1, ...force });
    await send('Input.dispatchMouseEvent', { type: 'mouseReleased', x, y, button: 'left', clickCount: 1 });
    await sleep(50);
}
async function clickOn(selector, opts) {
    const r = await js(`(() => { const r = document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
    await clickAt(r[0], r[1], opts);
}
/** What has focus, in words. */
const FOCUSED = `(() => { const e = document.activeElement; if (!e || e === document.body) return 'body';
    const name = e.getAttribute('aria-label') || (e.tagName === 'A' && e.id) || e.labels?.[0]?.textContent.trim() || e.textContent.trim().slice(0, 24) || e.id;
    return (e.getAttribute('role') || e.tagName.toLowerCase()) + ':' + name; })()`;
const focused = () => js(FOCUSED);
const part = (name) => `document.querySelector('[data-ui="${name}"]')`;
const input = part('combobox-input');
const popupEl = part('combobox-popup');
const emptyEl = part('combobox-empty');
const dialogEl = part('dialog');
const trigger = part('dialog-opener');
const activeOption = `(() => { const id = ${input}.getAttribute('aria-activedescendant'); const o = id && document.getElementById(id); return o ? (o.querySelector('span') ?? o).textContent.trim() : null; })()`;

const results = [];
function check(scenario, name, pass, observed) {
    results.push({ scenario, check: name, pass: !!pass, observed: typeof observed === 'string' ? observed : JSON.stringify(observed) });
    console.log(`${pass ? 'PASS' : 'FAIL'}  [${scenario}] ${name}: ${typeof observed === 'string' ? observed : JSON.stringify(observed)}`);
}
/** Records what happened where nothing is expected; not a check, and not counted as one. */
function observe(scenario, name, observed) {
    results.push({ scenario, check: name, pass: null, observed: typeof observed === 'string' ? observed : JSON.stringify(observed) });
    console.log(`OBSERVED  [${scenario}] ${name}: ${typeof observed === 'string' ? observed : JSON.stringify(observed)}`);
}

await send('Page.enable'); await send('Network.enable'); await send('Runtime.enable');
// A tab opened over the protocol is in the background: bring it forward so animation frames run, and let it keep focus.
await send('Page.bringToFront');
await send('Emulation.setFocusEmulationEnabled', { enabled: true });
// Records the URLs of requests the page aborts (an AbortSignal handed to fetch firing while the request runs).
await send('Page.addScriptToEvaluateOnNewDocument', { source: `(() => { const f = window.fetch; window.__aborted = [];
    window.fetch = (u, init) => { let done = false; init?.signal?.addEventListener('abort', () => { if (!done) window.__aborted.push(String(u)); });
        return f(u, init).finally(() => { done = true; }); }; })()` });
// The spike's service worker caches every build; this page doesn't need it, so it's kept out.
await send('Storage.clearDataForOrigin', { origin: BASE, storageTypes: 'service_workers,cache_storage' });
await send('Network.setBlockedURLs', { urls: ['*/sw.js'] });
await send('Network.setBypassServiceWorker', { bypass: true });
const errors = [];
on('Runtime.exceptionThrown', (p) => errors.push(p.exceptionDetails.exception?.description ?? p.exceptionDetails.text));
on('Runtime.consoleAPICalled', (p) => { if (p.type === 'error') errors.push(p.args.map((a) => a.value ?? a.description).join(' ')); });
await send('Fetch.enable', { patterns: [{ urlPattern: '*/api/v1/search/profiles*', requestStage: 'Request' }] });
await send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false });

async function load({ dir = 'ltr', reduce = false } = {}) {
    await send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: reduce ? 'reduce' : 'no-preference' }] });
    await js('window.__old = true');
    await send('Page.navigate', { url: BASE + '/ui' });
    if (!(await until(`!window.__old && document.readyState === 'complete' && window.__ui && ${input}`, 10000)))
        throw new Error('the page did not load: ' + JSON.stringify(await js(`[location.href, document.readyState, !!window.__old, !!window.__ui, document.body.innerHTML.slice(0, 300)]`)) + ' errors: ' + errors.join(' | '));
    if (dir === 'rtl') await js(`document.documentElement.dir = 'rtl'`);
    await js(`window.__ui.length = 0; document.activeElement?.blur(); true`);
}
const log = () => js(`window.__ui.map((e) => e.event + (e.detail != null ? '(' + e.detail + ')' : '')).join(' ')`);

// ---------- Loading: what the route downloads ----------
{
    await send('Page.navigate', { url: BASE + '/' });
    await until(`document.readyState === 'complete'`, 10000);
    await sleep(300);
    const home = await js(`performance.getEntriesByType('resource').filter((r) => r.name.includes('/assets/') && r.name.endsWith('.js')).map((r) => r.name.split('/').pop().replace(/-[\\w-]{8}\\.js$/, ''))`);
    check('load', 'the feed route loads no UI SDK code', !home.some((n) => n.startsWith('ui-demo') || n.startsWith('sheet')), home.join(', '));
    await load();
    const ui = await js(`performance.getEntriesByType('resource').filter((r) => r.name.includes('/assets/')).map((r) => r.name.split('/').pop().replace(/-[\\w-]{8}\\.(js|css)$/, '.$1'))`);
    check('load', '/ui loads the lazy chunk; the sheet chunk waits for a sheet', ui.includes('ui-demo.js') && !ui.includes('sheet-presentation.js'), ui.join(', '));
}

// ---------- Combobox ----------
async function combobox(scenario, dir) {
    await load({ dir });
    const roles = await js(`(() => { const i = ${input}; const t = ${part('combobox-trigger')};
        return { role: i.getAttribute('role'), autocomplete: i.getAttribute('aria-autocomplete'), expanded: i.getAttribute('aria-expanded'),
                 name: i.labels?.[0]?.textContent ?? (i.getAttribute('aria-labelledby') && document.getElementById(i.getAttribute('aria-labelledby'))?.textContent),
                 triggerTabIndex: t.tabIndex, triggerLabel: t.getAttribute('aria-label') }; })()`);
    check(scenario, 'input is a combobox named by its label, list autocomplete, collapsed', roles.role === 'combobox' && roles.autocomplete === 'list' && roles.expanded === 'false' && roles.name === 'Person', roles);
    check(scenario, 'the trigger button is out of the tab order and named', roles.triggerTabIndex === -1 && roles.triggerLabel === 'Show people', roles);

    // Tab order through the page.
    await js(`document.getElementById('before').focus()`);
    const order = [await focused()];
    for (let i = 0; i < 3; i++) { await key('Tab'); order.push(await focused()); }
    check(scenario, 'Tab: link, combobox, dialog opener, link', order[0] === 'a:before' && order[1] === 'combobox:Person' && order[2] === 'button:Invite…' && order[3] === 'a:after', order.join(' → '));
    const back = [];
    for (let i = 0; i < 3; i++) { await key('Tab', { shift: true }); back.push(await focused()); }
    check(scenario, 'Shift+Tab walks it back', back.join(' → ') === 'button:Invite… → combobox:Person → a:before', back.join(' → '));

    // No live region waits in the page before the list opens: the status and empty parts are inside the popup.
    observe(scenario, 'live regions in the page before the list opens', await js(`[...document.querySelectorAll('[role=status], [aria-live]')].map((e) => (e.getAttribute('role') ?? '') + '/' + (e.getAttribute('aria-live') ?? '')).join(', ') || 'none'`));

    // Typing loads options; the first is highlighted, focus stays in the input. The keys are 100 ms apart, inside the 150 ms debounce.
    await js(`${input}.focus()`);
    api.requests.length = 0; api.canceled = 0;
    await type('an', 100);
    const opened = await until(`${input}.getAttribute('aria-expanded') === 'true' && document.querySelectorAll('[role=option]').length > 0`);
    const st = await js(`(() => { const i = ${input}; const l = document.getElementById(i.getAttribute('aria-controls'));
        return { expanded: i.getAttribute('aria-expanded'), controls: l?.getAttribute('role'), options: [...document.querySelectorAll('[role=option]')].map((o) => (o.querySelector('span') ?? o).textContent.trim()),
                 status: document.querySelector('[role=status]')?.textContent.trim(), focus: document.activeElement === i }; })()`);
    check(scenario, 'typing opens the listbox it controls (aria-controls) with the loaded options', opened && st.controls === 'listbox' && st.options.length >= 3, st);
    check(scenario, 'one request for a burst of typing (debounce)', api.requests.length === 1 && api.requests[0] === 'an', `requests: ${JSON.stringify(api.requests)}`);
    check(scenario, 'status region (role=status) holds the count', /^\d+ people$/.test(st.status ?? ''), st.status);
    const first = await js(activeOption);
    const dump = await js(`({ input: [...${input}.attributes].map((a) => a.name + '=' + a.value).join(' '), options: [...document.querySelectorAll('[role=option]')].slice(0, 2).map((o) => [...o.attributes].map((a) => a.name + '=' + a.value).join(' ')), vis: document.visibilityState, focus: document.hasFocus() })`);
    check(scenario, 'first match highlighted via aria-activedescendant while focus stays in the input', first === st.options[0] && st.focus, { activedescendant: first, focusInInput: st.focus, dump });
    await key('ArrowDown');
    const second = await js(activeOption);
    await key('ArrowUp');
    const backTo = await js(activeOption);
    check(scenario, 'ArrowDown / ArrowUp move the highlight', second === st.options[1] && backTo === st.options[0], `${first} → ${second} → ${backTo}`);
    await key('ArrowUp');
    const wrapped = await js(activeOption);
    check(scenario, 'ArrowUp from the first wraps to the last', wrapped === st.options.at(-1), wrapped);
    // Home and End belong to the text caret in an editable combobox (APG); the highlight stays.
    await key('Home');
    const home = await js(`[${input}.selectionStart, ${activeOption}]`);
    await key('End');
    const end = await js(`[${input}.selectionStart, ${input}.value.length, ${activeOption}]`);
    check(scenario, 'Home / End move the caret, not the highlight', home[0] === 0 && end[0] === end[1] && home[1] === wrapped && end[2] === wrapped, { home, end });
    // Left and Right also belong to the caret, in either direction.
    await key('ArrowLeft');
    const left = await js(`[${input}.selectionStart, ${activeOption}]`);
    await key('ArrowRight');
    const right = await js(`[${input}.selectionStart, ${activeOption}]`);
    // Only that the highlight stays and the caret moved is checked; which way the offset goes in rtl isn't.
    check(scenario, `ArrowLeft / ArrowRight move the caret, not the highlight (${dir})`, left[0] !== right[0] && left[1] === wrapped && right[1] === wrapped, { left, right });
    // The popup is aligned at the input's inline start. Its width normally equals the input's, which would hide
    // a popup placed by its physical left edge in rtl, so here it is narrower than the input.
    {
        await js(`(() => { const s = document.createElement('style'); s.id = 'narrow'; s.textContent = '[data-ui="combobox-popup"] { width: 260px !important; }'; document.head.append(s); })()`);
        await key('ArrowDown'); await key('ArrowUp'); // let the popup place itself again
        await sleep(100);
        const pos = await js(`(() => { const i = ${input}.getBoundingClientRect(); const p = ${popupEl}.getBoundingClientRect();
            return { input: [Math.round(i.left), Math.round(i.right)], popup: [Math.round(p.left), Math.round(p.right)] }; })()`);
        await js(`document.getElementById('narrow').remove()`);
        const startAligned = dir === 'rtl' ? Math.abs(pos.input[1] - pos.popup[1]) <= 1 : Math.abs(pos.input[0] - pos.popup[0]) <= 1;
        check(scenario, `a popup narrower than the input sits at its inline start (${dir === 'rtl' ? 'right' : 'left'} edges meet)`, startAligned && pos.popup[1] - pos.popup[0] === 260, pos);
    }

    // Enter chooses.
    await key('ArrowDown'); // wraps to the first
    const pick = await js(activeOption);
    api.requests.length = 0;
    await key('Enter');
    await sleep(400);
    const chosen = await js(`({ value: ${input}.value, expanded: ${input}.getAttribute('aria-expanded'), page: document.getElementById('chosen').textContent, focus: ${FOCUSED} })`);
    check(scenario, 'Enter chooses the highlighted option, closes, keeps focus', chosen.value === pick && chosen.expanded === 'false' && chosen.page === 'Chosen: ' + pick && chosen.focus === 'combobox:Person', chosen);
    check(scenario, 'choosing makes no request (the wrapper searches only on typing)', api.requests.length === 0, `requests: ${JSON.stringify(api.requests)}`);

    // Reopening after a choice lists the chosen option alone, highlighted: the list matches the text, with no request.
    await key('ArrowDown');
    await until(`${input}.getAttribute('aria-expanded') === 'true'`);
    await sleep(50);
    const reopened = await js(`({ options: [...document.querySelectorAll('[role=option]')].map((o) => (o.querySelector('span') ?? o).textContent.trim()), highlighted: ${activeOption}, value: ${input}.value })`);
    check(scenario, 'ArrowDown after a choice lists the chosen option, highlighted, with no request', reopened.options.length === 1 && reopened.options[0] === pick && reopened.highlighted === pick && reopened.value === pick && api.requests.length === 0, { ...reopened, requests: api.requests });
    await key('Escape');

    // Typeahead replaces the results; a request overtaken by newer text is canceled.
    await js(`(() => { const i = ${input}; i.select(); })()`);
    api.requests.length = 0; api.canceled = 0;
    await js('window.__aborted.length = 0');
    await type('slow');
    await sleep(300); // the 'slow' request is now in flight (900 ms)
    await js(`${input}.select()`);
    await type('jo'); // replaces the text
    await until(`[...document.querySelectorAll('[role=option]')].some((o) => o.textContent.includes('Joanna'))`, 3000);
    await sleep(1000);
    const after = await js(`[...document.querySelectorAll('[role=option]')].map((o) => (o.querySelector('span') ?? o).textContent.trim())`);
    const aborted = await js('window.__aborted');
    check(scenario, "a newer query aborts the 'slow' request while it runs, and stale results never show", aborted.some((u) => u.includes('q=slow')) && after.length === 1 && after[0].startsWith('Joanna'), { requests: api.requests, abortedWhileRunning: aborted, canceledByChrome: api.canceled, options: after });

    // aria-busy while loading.
    await js(`${input}.select()`);
    await type('slow');
    await sleep(400);
    const busy = await js(`({ busy: document.querySelector('[role=listbox]')?.getAttribute('aria-busy'), status: document.querySelector('[role=status]')?.textContent.trim() })`);
    await until(`document.querySelector('[role=listbox]')?.getAttribute('aria-busy') !== 'true'`, 3000);
    check(scenario, 'listbox is aria-busy and the status says so while loading', busy.busy === 'true' && busy.status === 'Searching…', busy);

    // Escape closes and brings back the chosen label.
    await key('Escape');
    const esc = await js(`({ value: ${input}.value, expanded: ${input}.getAttribute('aria-expanded'), focus: ${FOCUSED} })`);
    check(scenario, 'Escape closes, keeps focus in the input and restores the chosen label', esc.expanded === 'false' && esc.value === pick && esc.focus === 'combobox:Person', esc);

    // Nothing found, and a failed search.
    await js(`${input}.select()`);
    await type('qqq');
    const empty = await until(`${emptyEl}?.textContent.includes('Nobody')`, 2000);
    const said = await js(`({ empty: ${emptyEl}?.textContent ?? null, emptyLive: ${emptyEl}?.getAttribute('aria-live') ?? ${emptyEl}?.getAttribute('role') ?? null, status: document.querySelector('[role=status]')?.textContent ?? null })`);
    check(scenario, 'no match shows the empty message', empty, said.empty);
    check(scenario, 'no match: the status is silent, so one message is spoken', empty && said.status === '', said);
    await js(`${input}.select()`);
    await type('err');
    const failed = await until(`document.querySelector('[role=status]')?.textContent.includes("Couldn't")`, 2000);
    const failSaid = await js(`({ status: document.querySelector('[role=status]')?.textContent ?? null, empty: ${emptyEl}?.textContent ?? null })`);
    check(scenario, 'a failed search says so in the status region, and only there', failed && !failSaid.empty, failSaid);

    // An outside press closes.
    await js(`${input}.select()`);
    await type('an');
    await until(`${input}.getAttribute('aria-expanded') === 'true'`);
    await clickOn('h1');
    await sleep(100);
    check(scenario, 'a press outside closes the list', await js(`${input}.getAttribute('aria-expanded') === 'false'`), await js(`${input}.getAttribute('aria-expanded')`));

    // Tab while the list is open: it closes without choosing, focus moves on, and the typed text gives way to
    // the chosen label (the text is a query, as with Escape).
    await js(`${input}.focus(); ${input}.select()`);
    await type('jo');
    await until(`${input}.getAttribute('aria-expanded') === 'true' && [...document.querySelectorAll('[role=option]')].some((o) => o.textContent.includes('Joanna'))`);
    await key('Tab');
    await sleep(150);
    const tabbed = await js(`({ expanded: ${input}.getAttribute('aria-expanded'), value: ${input}.value, page: document.getElementById('chosen').textContent, focus: ${FOCUSED} })`);
    check(scenario, 'Tab with the list open closes it without choosing, moves on, and puts back the chosen label', tabbed.expanded === 'false' && tabbed.value === pick && tabbed.page === 'Chosen: ' + pick && tabbed.focus === 'button:Invite…', tabbed);

    // The trigger button, pressed with a mouse and as a screen reader presses it (a click with no pointer
    // pressure): focus stays in the input, the list opens with the chosen option highlighted, and the label is
    // selected, so typing replaces it.
    const triggerSel = '[data-ui="combobox-trigger"]';
    const pressState = `({ focus: ${FOCUSED}, expanded: ${input}.getAttribute('aria-expanded'), highlighted: ${activeOption},
        options: [...document.querySelectorAll('[role=option]')].map((o) => (o.querySelector('span') ?? o).textContent.trim()),
        selected: [${input}.selectionStart, ${input}.selectionEnd, ${input}.value.length], value: ${input}.value })`;
    for (const [how, opts] of [['a mouse press', { mouse: true }], ['a virtual press', {}]]) {
        api.requests.length = 0;
        await clickOn(triggerSel, opts);
        await until(`${input}.getAttribute('aria-expanded') === 'true'`);
        await sleep(100);
        const pressed = await js(pressState);
        check(scenario, `${how} on the trigger after a choice: focus stays in the input, the chosen option is highlighted, the label selected`,
            pressed.focus === 'combobox:Person' && pressed.expanded === 'true' && pressed.highlighted === pick && pressed.options.length === 1
                && pressed.selected[0] === 0 && pressed.selected[1] === pressed.selected[2] && api.requests.length === 0, { ...pressed, requests: api.requests });
        await type('jo');
        // 'jo' was searched before, so the answer may come from the options' cache, with no request.
        await until(`[...document.querySelectorAll('[role=option]')].some((o) => o.textContent.includes('Joanna'))`, 2000);
        const typed = await js(`({ value: ${input}.value, options: [...document.querySelectorAll('[role=option]')].map((o) => (o.querySelector('span') ?? o).textContent.trim()) })`);
        check(scenario, `typing after ${how} on the trigger replaces the label and searches for the new text`, typed.value === 'jo' && typed.options.length === 1 && typed.options[0] === 'Joanna Smith', { ...typed, requests: api.requests });
        await key('Escape'); // closes, and the label comes back
        await sleep(100);
        await js(`document.getElementById('after').focus()`);
    }

    // Clearing the text clears the value. Escape then undoes the edit: the label and the value come back
    // together. Tab leaves both empty.
    await js(`${input}.focus(); ${input}.select()`);
    await key('Backspace');
    await sleep(100);
    const cleared = await js(`({ value: ${input}.value, page: document.getElementById('chosen').textContent })`);
    await key('Escape');
    await sleep(150);
    const undone = await js(`({ value: ${input}.value, page: document.getElementById('chosen').textContent, expanded: ${input}.getAttribute('aria-expanded'), focus: ${FOCUSED} })`);
    check(scenario, 'clearing the text clears the value, and Escape then brings back the label and the value together',
        cleared.value === '' && cleared.page === 'Nobody chosen' && undone.value === pick && undone.page === 'Chosen: ' + pick && undone.expanded === 'false' && undone.focus === 'combobox:Person', { cleared, undone });
    await js(`${input}.select()`);
    await key('Backspace');
    await sleep(100);
    await key('Tab');
    await sleep(150);
    const gone = await js(`({ value: ${input}.value, page: document.getElementById('chosen').textContent, focus: ${FOCUSED} })`);
    check(scenario, 'clearing the text and pressing Tab leaves the input empty and nobody chosen', gone.value === "" && gone.page === "Nobody chosen" && gone.focus === "button:Invite…", gone);

    // The trigger with nothing typed and nothing chosen: focus stays in the input and the list says what to do.
    for (const [how, opts] of [['a mouse press', { mouse: true }], ['a virtual press', {}]]) {
        await clickOn(triggerSel, opts);
        await until(`${input}.getAttribute('aria-expanded') === 'true'`);
        await sleep(100);
        const blank = await js(`({ focus: ${FOCUSED}, expanded: ${input}.getAttribute('aria-expanded'), empty: ${emptyEl}?.textContent ?? null, status: document.querySelector('[role=status]')?.textContent ?? null })`);
        check(scenario, `${how} on the trigger with nothing chosen: focus stays in the input and the list prompts for a name`,
            blank.focus === 'combobox:Person' && blank.expanded === 'true' && blank.empty === 'Type a name or handle.' && blank.status === '', blank);
        await key('Escape');
        await sleep(100);
        await js(`document.getElementById('after').focus()`);
    }
}

// ---------- Dialog ----------
async function dialog(scenario, dir) {
    await load({ dir });
    const t = await js(`({ haspopup: ${trigger}.getAttribute('aria-haspopup'), expanded: ${trigger}.getAttribute('aria-expanded') })`);
    check(scenario, 'opener advertises a dialog (aria-haspopup=dialog; APG asks no aria-expanded of a dialog opener)', t.haspopup === 'dialog', t);

    await js(`${trigger}.focus()`);
    await key('Enter');
    await until(dialogEl);
    await sleep(350);
    const d = await js(`(() => { const d = ${dialogEl}; const by = (a) => d.getAttribute(a)?.split(' ').map((id) => document.getElementById(id)?.textContent).join(' ');
        return { role: d.getAttribute('role'), modal: d.getAttribute('aria-modal'), labelledby: by('aria-labelledby'), describedby: by('aria-describedby'),
                 expanded: ${trigger}.getAttribute('aria-expanded'), focus: ${FOCUSED}, focusInside: d.contains(document.activeElement),
                 outsideInert: !!document.getElementById('before').closest('[inert]'), ariaHidden: !!document.getElementById('before').closest('[aria-hidden=true]'),
                 element: d.tagName.toLowerCase() + (d.getAttribute('popover') ? '[popover=' + d.getAttribute('popover') + ']' : ''), modalPseudo: d.matches(':modal'), popoverOpen: d.matches(':popover-open'), vis: document.visibilityState,
                 scrollLocked: getComputedStyle(document.documentElement).overflow + '/' + getComputedStyle(document.body).overflow }; })()`);
    check(scenario, 'Enter on the opener opens it: role=dialog, aria-modal, labelled by its title, described by its text', d.role === 'dialog' && d.modal === 'true' && d.labelledby === 'Invite to the group' && d.describedby?.startsWith('They get'), d);
    check(scenario, 'focus moves into the dialog (first field)', d.focusInside && d.focus === 'input:Message', d.focus);
    check(scenario, 'the page behind is inert and does not scroll', d.outsideInert && /hidden|clip/.test(d.scrollLocked), { inert: d.outsideInert, overflow: d.scrollLocked });

    const ring = [await focused()];
    for (let i = 0; i < 6; i++) { await key('Tab'); ring.push(await focused()); }
    const inside = await js(`${dialogEl}.contains(document.activeElement)`);
    check(scenario, 'Tab cycles inside the dialog and wraps (radio group is one stop)', inside && ring[0] === ring[5] && ring.slice(0, 5).filter((r) => r.startsWith('radio')).length === 1, ring.join(' → '));
    await js(`document.getElementById('message').focus()`);
    await key('Tab', { shift: true });
    const wrapBack = await focused();
    check(scenario, 'Shift+Tab from the first wraps to the last', wrapBack === ring[4], `input:Message → ${wrapBack}`);
    // Something outside can't take focus while it's open.
    await js(`document.getElementById('after').focus()`);
    check(scenario, 'focus cannot be moved to the page behind', await js(`${dialogEl}.contains(document.activeElement) || document.activeElement === document.body`), await focused());

    // The radio group: arrows move and check, mirrored in right-to-left text.
    await js(`[...${dialogEl}.querySelectorAll('[role=radio]')].find((r) => r.getAttribute('aria-checked') === 'true').focus()`);
    const checked = () => js(`[...${dialogEl}.querySelectorAll('[role=radio]')].find((r) => r.getAttribute('aria-checked') === 'true')?.parentElement.textContent.trim()`);
    const start = await checked();
    const forward = dir === 'rtl' ? 'ArrowLeft' : 'ArrowRight';
    const backward = dir === 'rtl' ? 'ArrowRight' : 'ArrowLeft';
    await key(forward);
    const f1 = await checked();
    await key(backward);
    const b1 = await checked();
    check(scenario, `${forward} checks the next radio, ${backward} the previous (${dir})`, start === 'Member' && f1 === 'Moderator' && b1 === 'Member', `${start} → ${f1} → ${b1}`);
    await key('ArrowDown'); const down = await checked();
    await key('ArrowUp'); const up = await checked();
    check(scenario, 'ArrowDown / ArrowUp keep their direction', down === 'Moderator' && up === 'Member', `${down} → ${up}`);
    await key('End'); const e = await checked();
    await key('Home'); const h = await checked();
    observe(scenario, 'Home / End on the radio group (not in the APG radio pattern)', `End → ${e}, Home → ${h}`);

    await key('Escape');
    await until(`!${dialogEl}?.checkVisibility()`, 2000);
    const closed = await js(`({ open: !!${dialogEl} && ${dialogEl}.checkVisibility(), focus: ${FOCUSED}, inert: !!document.getElementById('before').closest('[inert]') })`);
    check(scenario, 'Escape closes and returns focus to the opener; the page is usable again', !closed.open && closed.focus === 'button:Invite…' && !closed.inert, closed);

    await key(' ');
    await until(dialogEl);
    await sleep(350);
    check(scenario, 'Space on the opener opens it', await js(`${dialogEl}?.checkVisibility()`), await focused());
    await clickAt(8, 790); // the backdrop, away from the dialog
    await sleep(400);
    const outside = await js(`({ open: !!${dialogEl} && ${dialogEl}.checkVisibility(), focus: ${FOCUSED} })`);
    check(scenario, 'a press on the backdrop closes and returns focus to the opener', !outside.open && outside.focus === 'button:Invite…', outside);

    await key('Enter');
    await until(dialogEl);
    await sleep(350);
    await clickOn('[data-ui="dialog"] .ui-dialog-description');
    const stays = await js(`${dialogEl}?.checkVisibility()`);
    check(scenario, 'a press inside keeps it open', stays, stays);
    await js(`[...${dialogEl}.querySelectorAll('button')].find((b) => b.textContent === 'Cancel').focus()`);
    await key('Enter');
    await sleep(400);
    const viaClose = await js(`({ open: !!${dialogEl} && ${dialogEl}.checkVisibility(), focus: ${FOCUSED} })`);
    check(scenario, 'a Close button closes and returns focus to the opener', !viaClose.open && viaClose.focus === 'button:Invite…', viaClose);
    if (dir === 'rtl') {
        await key('Enter'); await until(dialogEl); await sleep(350);
        const x = await js(`(() => { const d = ${dialogEl}.getBoundingClientRect(); const b = ${dialogEl}.querySelector('.ui-dialog-x').getBoundingClientRect(); return { closeOnLeft: b.left - d.left < d.right - b.right }; })()`);
        check(scenario, 'the close icon sits at the inline end (left in rtl; wrapper CSS)', x.closeOnLeft, x);
        await key('Escape'); await sleep(350);
    }
    // The page hears the wrapper's reasons, and the value of the button that closed it.
    const events = (await log()).split(' ').filter((e) => /^(open|close)\(/.test(e)).join(' ');
    const expected = 'open(trigger) close(escape) open(trigger) close(outside) open(trigger) close(close:cancel)' + (dir === 'rtl' ? ' open(trigger) close(escape)' : '');
    check(scenario, "open and close reasons reach the page in the wrapper's words, with the closing button's value", events === expected, events);
}

// ---------- Motion ----------
async function motion(scenario, reduce) {
    await load({ reduce });
    await js(`${trigger}.focus(); window.__frames = []; (function f(t) { window.__frames.push(t); requestAnimationFrame(f); })(performance.now()); true`);
    await key('Enter');
    await until(dialogEl);
    await sleep(16);
    const running = await js(`document.getAnimations().map((a) => a.transitionProperty || a.animationName).join(',')`);
    const settled = await until(`window.__ui.some((e) => e.event === 'opened')`, 2000);
    const opened = await js(`window.__ui.find((e) => e.event === 'opened')?.at - window.__ui.find((e) => e.event === 'open')?.at`);
    const events = await log();
    const maxFrameGapMs = await js(`Math.round(Math.max(...window.__frames.slice(1).map((t, i) => t - window.__frames[i])))`);
    const dur = await js(`getComputedStyle(${dialogEl}).transitionDuration`);
    await key('Escape');
    await until(`window.__ui.some((e) => e.event === 'closed')`, 2000);
    const ms = Math.round(opened);
    await js(`${input}.focus()`);
    await type('an');
    await until(`${input}.getAttribute('aria-expanded') === 'true'`);
    await sleep(16);
    const popupAnims = await js(`document.getAnimations().length`);
    const popupDur = await js(`getComputedStyle(${popupEl}).transitionDuration`);
    if (reduce) {
        check(scenario, 'reduced motion: dialog opens with no transition and settles at once', settled && running === '' && /^0s/.test(dur) && ms < 120, { runningAnimations: running || 'none', transitionDuration: dur, openToSettledMs: ms, maxFrameGapMs, events });
        check(scenario, 'reduced motion: combobox popup has no transition', popupAnims === 0 && /^0s/.test(popupDur), { animations: popupAnims, transitionDuration: popupDur });
    } else {
        check(scenario, 'full motion (control): dialog transitions and settles after them', settled && running !== '' && ms >= 200, { runningAnimations: running, transitionDuration: dur, openToSettledMs: ms, maxFrameGapMs, events });
    }
}

try {
    await combobox('combobox ltr', 'ltr');
    await combobox('combobox rtl', 'rtl');
    await dialog('dialog ltr', 'ltr');
    await dialog('dialog rtl', 'rtl');
    await motion('motion', false);
    await motion('reduced motion', true);
} catch (e) {
    check('harness', 'ran to the end', false, String(e?.stack ?? e));
}
const asserted = results.filter((r) => r.pass !== null);
const failed = asserted.filter((r) => !r.pass).length;
if (errors.length) console.log('page errors:', errors);
console.log(`\n${asserted.length - failed} of ${asserted.length} checks passed, ${failed} failed; ${results.length - asserted.length} observations`);
const out = process.argv.indexOf('--json');
if (out > 0) fs.writeFileSync(process.argv[out + 1], JSON.stringify(results, null, 2));
await fetch(`http://127.0.0.1:9333/json/close/${tab.id}`);
ws.close();
process.exit(failed ? 1 : 0);
