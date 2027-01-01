// View transitions on a member's pages (docs/web-transitions.md). Run by scripts/e2e.mjs as the owner
// (`me`); `E2E_ONLY=transitions` runs it alone. It makes no account: a feed
// post with a picture and an article through the API, as `me`.
//
// A recorder installed before any script of the page wraps `document.startViewTransition`: for every transition it
// keeps its types, the `view-transition-name` of every element when it starts (the view leaving) and once its update
// has run (the view coming), whether `ready` settled or why not, and when each happened. Then:
//
// - a card's time → its item runs one transition, `forward`, with the card's picture and author line named on the
//   leaving side and the item view's on the coming side, and no name twice on either side;
// - Back runs it reversed (`back`, the item view's parts into the same card, at its place) and focus lands where it
//   does with no transition (reduced motion, the same steps);
// - reduced motion runs none;
// - a profile's Timeline → About keeps the header the same element, the header named on both sides;
// - a person's row on People → their profile morphs the picture and the name into the header, and back;
// - a picture → the viewer grows it, and Escape puts it back;
// - in a window wide enough for the detail pane (desktop/pane.tsx), a card or a notification opens its item beside
//   the list as one transition (`same pane`), the list's address kept and no history entry made; Escape shrinks it
//   back into its card and focus returns to the link; the address opens it again, a narrow window shows the item's
//   page instead, and reduced motion runs none;
// - no transition fails (InvalidStateError, a name twice) and nothing is logged about one;
// - the frame's standing notice leaves as one transition when the account's standing changes on the page
//   (`standingLeaves`, which scripts/e2e-sign-up.mjs calls once the new member's address is confirmed elsewhere).
//
// It prints how long a click takes to draw the next view (click to the first frame that shows it, and to the end of
// the animation), with and without transitions, as load/results.md records.

import { listFlow } from './e2e-flow.mjs';

/** The recorder (see above), as a script for Page.addScriptToEvaluateOnNewDocument. */
const RECORDER = `window.__vts = []; (() => {
    // What a click (or a call) is waited on for: the first frame where __want is drawn, from __t0.
    window.__watch = () => requestAnimationFrame(function step(now) { if (document.querySelector(window.__want)) { window.__drawn = Math.round(now - window.__t0); window.__want = null; } else requestAnimationFrame(step); });
    window.__arm = (want) => { window.__want = want; window.__drawn = null; window.__t0 = null; };
    addEventListener('click', (e) => { if (window.__want && window.__t0 === null) { window.__t0 = e.timeStamp; window.__watch(); } }, true);
    // The interaction's own time (Event Timing, as INP counts it): input to the next frame painted.
    window.__events = [];
    try { new PerformanceObserver((l) => { for (const e of l.getEntries()) if (e.interactionId) window.__events.push({ at: e.startTime, d: e.duration }); }).observe({ type: 'event', durationThreshold: 16, buffered: true }); } catch {}
    const start = Document.prototype.startViewTransition;
    if (!start) return;
    const names = () => { const out = []; for (const e of document.querySelectorAll('*')) { const n = getComputedStyle(e).viewTransitionName; if (n && n !== 'none') out.push(n); } return out; };
    Document.prototype.startViewTransition = function (arg) {
        const update = typeof arg === 'function' ? arg : arg && arg.update;
        const rec = { at: Math.round(performance.now()), types: arg && arg.types ? [...arg.types] : null, vt: document.documentElement.dataset.vt || null, old: names(), new: null, ready: null, readyAt: null, done: null };
        window.__vts.push(rec);
        const wrapped = async () => { rec.oldY = Math.round(scrollY); if (update) await update(); rec.new = names(); };
        const t = start.call(this, typeof arg === 'function' ? wrapped : Object.assign({}, arg, { update: wrapped }));
        t.ready.then(() => { rec.ready = 'ok'; rec.readyAt = Math.round(performance.now()); }, (e) => { rec.ready = e.name; });
        t.finished.then(() => { rec.done = Math.round(performance.now()); }, () => { rec.done = 'rejected'; });
        return t;
    };
})();`;

/**
 * The frame's standing notice leaving the page it is on (frame/standing.tsx) when `change` confirms the account
 * elsewhere: the socket's `me` frame redraws the frame as one transition, `same`, with the notice named on the leaving
 * side and not on the coming one, and no name twice. The recorder is put in this page as it is, as the change must
 * come without a load. Answers whether the notice left.
 */
export async function standingLeaves({ js, until, check, sleep }, change) {
    await js(`if (!window.__vts) { ${RECORDER} } window.__vts.length = 0;`);
    await change();
    const gone = await until(`!document.querySelector('[data-ui="standing"]')`, 10000);
    await sleep(500);
    const vts = await js('window.__vts');
    const one = vts.length === 1 && vts[0].ready === 'ok' ? vts[0] : null;
    const unique = (names) => !!names && new Set(names).size === names.length;
    check(
        'sign-up',
        'the standing notice leaves as one transition when the account is confirmed elsewhere: same, the notice named on the leaving side only, no name twice',
        gone && one?.vt === 'same' && one.old.includes('vt-standing') && !one.new.includes('vt-standing') && unique(one.old) && unique(one.new),
        vts.map((v) => ({ vt: v.vt, ready: v.ready, old: v.old, new: v.new })),
    );
    return gone;
}

/** A PNG of one colour, `w` by `h` (as scripts/e2e-member.mjs makes them). */
async function png(w, h, rgb) {
    const { crc32, deflateSync } = await import('node:zlib');
    const chunk = (type, data) => {
        const len = Buffer.alloc(4);
        len.writeUInt32BE(data.length);
        const body = Buffer.concat([Buffer.from(type), data]);
        const crc = Buffer.alloc(4);
        crc.writeUInt32BE(crc32(body) >>> 0);
        return Buffer.concat([len, body, crc]);
    };
    const head = Buffer.alloc(13);
    head.writeUInt32BE(w, 0);
    head.writeUInt32BE(h, 4);
    head[8] = 8;
    head[9] = 2;
    const row = Buffer.concat([Buffer.from([0]), Buffer.from(Array.from({ length: w * 3 }, (_, i) => rgb[i % 3]))]);
    const raw = Buffer.concat(Array.from({ length: h }, () => row));
    return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', head), chunk('IDAT', deflateSync(raw)), chunk('IEND', Buffer.alloc(0))]);
}

/** With VT_SHOTS=dir, a picture of the screen `ms` after now, mid-transition, to look at by hand. */
async function midShot(send, name, ms = 90) {
    const dir = process.env.VT_SHOTS;
    if (!dir) return;
    const { mkdirSync, writeFileSync } = await import('node:fs');
    mkdirSync(dir, { recursive: true });
    await new Promise((r) => setTimeout(r, ms));
    const { result } = await send('Page.captureScreenshot', { format: 'png' });
    if (result?.data) writeFileSync(`${dir}/${name}.png`, Buffer.from(result.data, 'base64'));
}

/** How long after a navigation a page drawn late still has its transition (app/transition.ts). */
const READY_MS = 300;

const median = (xs) => {
    const s = xs.filter((x) => typeof x === 'number').sort((a, b) => a - b);
    return s.length ? s[Math.floor(s.length / 2)] : null;
};

export async function transitionChecks(ctx) {
    const { API, api, go, js, until, check, ui, send, sleep, viewport, clickOn, hold, key, typeText, nextCode, media, errors, logs, me, other, transitionChunk, alone, unbuilt } = ctx;
    const S = 'transitions';
    const profile = (await api('GET', '/me', undefined, me.token)).active_profile_id;
    const form = new FormData();
    form.append('file', new Blob([await png(480, 300, [60, 120, 200])], { type: 'image/png' }), 'transition.png');
    const uploaded = await fetch(API + '/uploads', { method: 'POST', headers: { authorization: `Bearer ${me.token}` }, body: form }).then((r) => r.json());
    const pictured = await api('POST', '/feed-posts', { body_html: '<p>A picture of the transitions check</p>', media_ids: [uploaded.id] }, me.token);
    const article = await api('POST', '/posts', { title: 'An article of the transitions check', body_html: '<p>Its body.</p>', audience: 'public' }, me.token);
    const feed = `[data-ui="feed"][data-feed="timeline.profile"]`;
    const cardOf = (item) => `${feed} [data-ui="feed-card"][data-item="${item}"]`;
    const errorsBefore = errors.length;
    const logsBefore = logs.length;

    const { result: installed } = await send('Page.addScriptToEvaluateOnNewDocument', { source: RECORDER });
    const records = () => js(`window.__vts`);
    /** Opens `path` and waits for `sel`, a CSS selector or an expression. */
    const ready = async (path, sel) => {
        await go(path);
        await until(/document\./.test(sel) ? sel : `document.querySelector(${JSON.stringify(sel)})`, 10000);
        // The transitions' chunk comes once the page is up (app/router.tsx).
        await until(`performance.getEntriesByType('resource').some((r) => r.name.endsWith('/${transitionChunk}'))`, 5000);
        await sleep(300);
        await js(`window.__vts.length = 0`);
    };
    /**
     * Arms the page to time the next click (or, with `now`, from now) to the first frame where `sel` is drawn, by
     * animation frames, which a transition's update holds back; `drawn` reads it once it has been seen.
     */
    const arm = (sel, then = '') => js(`window.__arm(${JSON.stringify(sel)}); ${then ? `window.__t0 = performance.now(); window.__watch(); ${then}` : ''}`);
    const drawn = async () => {
        if (!(await until(`window.__drawn !== null`, 5000))) return { drawn: null, t0: null, inp: null };
        await sleep(100);
        // Under 16 ms Event Timing reports nothing: then the interaction took less than that.
        return js(`({ drawn: window.__drawn, t0: window.__t0, inp: Math.round(Math.max(0, ...window.__events.filter((e) => e.at >= window.__t0 - 2).map((e) => e.d))) })`);
    };
    const focusNow = () => js(`(() => { const e = document.activeElement; return !e || e === document.body ? 'body' : (e.dataset.ui || e.tagName.toLowerCase()) + (e.id ? '#' + e.id : ''); })()`);
    const unique = (names) => !names || new Set(names).size === names.length;
    const has = (names, ...want) => !!names && want.every((n) => names.includes(n));
    /** The one transition a change ran, when it started that one alone: none started and skipped before it. */
    const ranOne = (vts) => (vts.length === 1 && vts[0].ready === 'ok' ? vts[0] : null);

    /** Card → item → Back, by a click on the card's time and history.back(), with what was seen. */
    let shots = 0;
    async function cardAndBack() {
        await ready(`/people/${profile}`, cardOf(pictured.object.id));
        await js(`document.querySelector('${cardOf(pictured.object.id)} a.when').scrollIntoView({ block: 'center' })`);
        await sleep(200);
        const offset = await js(`Math.round(document.querySelector('${cardOf(pictured.object.id)}').getBoundingClientRect().top)`);
        await arm(`[data-ui="item-view"][data-id="${pictured.object.id}"]`);
        await clickOn(`${cardOf(pictured.object.id)} a.when`);
        if (shots++ === 0) await midShot(send, 'card-to-item', 40);
        const there = await drawn();
        await until(`${ui('item-view')}?.dataset.whole !== undefined`, 8000);
        await sleep(450);
        const opened = { ...there, focus: await focusNow(), vts: await records() };
        await js(`window.__vts.length = 0`);
        await arm(cardOf(pictured.object.id), 'history.back()');
        if (shots === 1) await midShot(send, 'item-to-card', 80);
        const again = await drawn();
        await until(`document.querySelector('${cardOf(pictured.object.id)}')`, 8000);
        await sleep(450);
        return {
            opened,
            back: { ...again, focus: await focusNow(), vts: await records(), offset: await js(`Math.round(document.querySelector('${cardOf(pictured.object.id)}')?.getBoundingClientRect().top ?? -1)`), was: offset },
        };
    }

    try {
        await viewport(1280, 800);
        await media();
        // ---------- Card → item, and Back ----------
        const runs = [];
        for (let i = 0; i < 5; i++) runs.push(await cardAndBack());
        // One transition each way, never one started and skipped. Back to the profile's held page waits for what its
        // header needs (its connections, asked for again), so a draw later than READY_MS after Back is a plain swap by
        // design: told apart by the time Back took to draw, and only then allowed.
        const one = (vts, way) => vts.length === 1 && vts[0].ready === 'ok' && vts[0].vt === way;
        const slow = (r) => r.back.vts.length === 0 && typeof r.back.drawn === 'number' && r.back.drawn > READY_MS;
        const first = runs.find((r) => one(r.back.vts, 'back')) ?? runs[0];
        const open = first.opened.vts;
        const o = open[0];
        check(S, 'a card’s time → its item runs one transition, forward, none skipped', one(open, 'forward') && o.types?.join() === 'forward', open.map((v) => ({ vt: v.vt, types: v.types, ready: v.ready })));
        // The frame's own part is the top bar, or the sidebar that stands in for it (members' default).
        const framed = (names) => has(names, 'vt-bar') || has(names, 'vt-rail');
        check(S, 'its picture and author line are named on the card, and the item view’s on the other side, with the frame’s', has(o?.old, 'vt-media', 'vt-who') && framed(o?.old) && has(o?.new, 'vt-media', 'vt-who') && framed(o?.new), { old: o?.old, new: o?.new });
        check(S, 'no name is held twice on either side', unique(o?.old) && unique(o?.new), { old: o?.old, new: o?.new });
        const b = first.back.vts[0];
        check(S, 'Back to the held page runs it reversed as one transition: back, the item view’s parts into the same card', one(first.back.vts, 'back') && has(b.old, 'vt-media', 'vt-who') && has(b.new, 'vt-media', 'vt-who') && unique(b.old) && unique(b.new), first.back.vts);
        check(S, 'and the card is back at its place', Math.abs(first.back.offset - first.back.was) <= 2, { was: first.back.was, now: first.back.offset });
        check(S, 'every one of five runs does the same: one transition each way, or for Back a plain swap only when its page drew later than READY_MS', runs.every((r) => one(r.opened.vts, 'forward') && (one(r.back.vts, 'back') || slow(r))), runs.map((r) => ({ open: r.opened.vts.map((v) => v.ready), back: r.back.vts.map((v) => v.ready), backDrawn: r.back.drawn })));

        // Back from an item read further down: the leaving picture is where the reader left it (the browser puts the
        // scroll back for the entry before the transition takes it), and the card comes back to its place.
        await viewport(1280, 480);
        await ready(`/people/${profile}`, cardOf(pictured.object.id));
        await js(`document.querySelector('${cardOf(pictured.object.id)} a.when').scrollIntoView({ block: 'center' })`);
        await sleep(200);
        const place = await js(`Math.round(document.querySelector('${cardOf(pictured.object.id)}').getBoundingClientRect().top)`);
        await clickOn(`${cardOf(pictured.object.id)} a.when`);
        await until(`${ui('item-view')}?.dataset.whole !== undefined`, 8000);
        await sleep(450);
        const read = await js(`(() => { scrollTo(0, Math.min(150, document.documentElement.scrollHeight - innerHeight)); return Math.round(scrollY); })()`);
        await sleep(300);
        await js(`window.__vts.length = 0; history.back()`);
        await until(`document.querySelector('${cardOf(pictured.object.id)}')`, 8000);
        await sleep(450);
        const leaving = ranOne(await records());
        const placed = await js(`Math.round(document.querySelector('${cardOf(pictured.object.id)}').getBoundingClientRect().top)`);
        check(S, 'Back from an item read further down: its picture is taken where the reader left it, and the card comes back to its place', read > 0 && leaving?.vt === 'back' && leaving.oldY === read && Math.abs(placed - place) <= 2, { read, oldY: leaving?.oldY, place, placed });
        await viewport(1280, 800);

        // The article: its title morphs too.
        await ready(`/people/${profile}`, cardOf(article.id));
        await clickOn(`${cardOf(article.id)} .card-title a`);
        await until(`${ui('item-view')}?.dataset.whole !== undefined`, 8000);
        await sleep(450);
        const titled = (await records())[0];
        check(S, 'an article’s card title morphs into the item’s heading', has(titled?.old, 'vt-title', 'vt-who') && has(titled?.new, 'vt-title', 'vt-who') && titled.ready === 'ok', titled && { old: titled.old, new: titled.new, ready: titled.ready });

        // ---------- A feed drawn as a list: the switch crossfades it in place, and a row's title morphs into its item ----------
        await ready(`/people/${profile}`, cardOf(article.id));
        const rowOf = (item) => `${feed} [data-ui="feed-row"][data-item="${item}"]`;
        await clickOn(`${feed} [data-ui="feed-view-list"]`);
        // Every item redrawn, not only the list around them: no card left among the rows.
        const listed = await until(`!!document.querySelector('${rowOf(article.id)}') && !document.querySelector('${feed} [data-ui="feed-card"]')`, 5000);
        await sleep(450);
        const toList = await records();
        check(S, 'Cards → List redraws the feed as rows in one transition (same), unique names', listed && ranOne(toList)?.vt === 'same' && unique(ranOne(toList)?.old) && unique(ranOne(toList)?.new), toList.map((v) => ({ vt: v.vt, ready: v.ready })));
        await js(`window.__vts.length = 0`);
        await clickOn(`${rowOf(article.id)} .feed-row-title a`);
        await until(`${ui('item-view')}?.dataset.whole !== undefined`, 8000);
        await sleep(450);
        const fromRow = (await records())[0];
        check(S, 'a list row’s title morphs into the item’s heading', has(fromRow?.old, 'vt-title') && has(fromRow?.new, 'vt-title') && fromRow.ready === 'ok' && unique(fromRow.old) && unique(fromRow.new), fromRow && { old: fromRow.old, new: fromRow.new, ready: fromRow.ready });
        // The feed back to cards, as the checks after it read them.
        await ready(`/people/${profile}`, `${feed} [data-ui="feed-view-cards"]`);
        await clickOn(`${feed} [data-ui="feed-view-cards"]`);
        const carded = await until(`!!document.querySelector('${cardOf(article.id)}') && !document.querySelector('${feed} [data-ui="feed-row"]')`, 5000);
        check(S, 'and List → Cards redraws every row as a card, none left behind', carded);

        // ---------- Between pages this app doesn't answer yet ----------
        // The layout says what is at each, so the one being left stays until it has.
        const [here, there] = await unbuilt();
        await ready(here, `[data-ui="not-here-yet"]`);
        const elsewhere = async (go) => {
            await js(`window.__vts.length = 0; window.__left = document.querySelector('[data-ui="not-here-yet"]'); window.__blank = 0; window.__see = new MutationObserver(() => { if (document.querySelector('main > [aria-busy]:empty, main .page[aria-busy]:empty')) window.__blank++; }); window.__see.observe(document.querySelector('main'), { childList: true, subtree: true })`);
            await go();
            await until(`document.querySelector('[data-ui="not-here-yet"]') && document.querySelector('[data-ui="not-here-yet"]') !== window.__left`, 5000);
            await sleep(450);
            return { vts: await records(), blank: await js(`window.__see.disconnect(), window.__blank`), path: await js(`location.pathname`), focus: await js(`document.activeElement === document.querySelector('main h1')`) };
        };
        const toThere = () => js(`(() => { const a = document.createElement('a'); a.href = '${there}'; document.querySelector('main').append(a); a.click(); a.remove(); })()`);
        const onward = await elsewhere(toThere);
        const homeward = await elsewhere(() => js(`history.back()`));
        check(S, 'a move between two pages this app doesn’t answer crossfades once, the page left shown until the next is known, and back', [[onward, 'forward', there], [homeward, 'back', here]].every(([r, way, path]) => r.path === path && r.blank === 0 && r.focus && ranOne(r.vts)?.vt === way && unique(ranOne(r.vts).old) && unique(ranOne(r.vts).new)), [onward, homeward].map((r) => ({ ...r, vts: r.vts.map((v) => ({ vt: v.vt, ready: v.ready })) })));
        // The layout's answer held back once: the page left stays, and nothing starts before it has come.
        const wait = 150;
        await js(`window.__fetch = window.fetch; window.__asked = window.__came = null; window.fetch = async (what, how) => {
            if (!String(what?.url ?? what).includes('/layout/resolve')) return window.__fetch(what, how);
            window.__asked = performance.now();
            const answer = await window.__fetch(what, how);
            await new Promise((r) => setTimeout(r, Math.max(0, ${wait} - (performance.now() - window.__asked))));
            window.__came = Math.round(performance.now());
            window.fetch = window.__fetch;
            return answer;
        }`);
        const later = await elsewhere(toThere);
        const heldBack = await js(`({ waited: Math.round(window.__came - window.__asked), came: window.__came })`);
        const started = later.vts.map((v) => ({ vt: v.vt, ready: v.ready, after: v.at - heldBack.came }));
        check(S, 'the same with the answer held back: no transition before it, one with it, the page left shown until then', later.path === there && later.blank === 0 && heldBack.waited >= wait - 1 && ranOne(later.vts)?.vt === 'forward' && started[0].after >= 0, { ...heldBack, started, blank: later.blank });
        await elsewhere(() => js(`history.back()`));

        // The answer came in time, and the browser is slow to take the pictures: the time limit passes under them.
        await js(`document.startViewTransition = function (arg) { const update = typeof arg === 'function' ? arg : arg.update; const slow = async () => { await new Promise((r) => setTimeout(r, ${READY_MS + 100})); await update(); }; delete document.startViewTransition; return document.startViewTransition(typeof arg === 'function' ? slow : { ...arg, update: slow }); }`);
        const slowly = await elsewhere(toThere);
        check(S, 'and an answer that has come isn’t preceded by a blank page, however long its transition takes to start', slowly.path === there && slowly.blank === 0 && ranOne(slowly.vts)?.vt === 'forward', { blank: slowly.blank, vts: slowly.vts.map((v) => ({ vt: v.vt, ready: v.ready, took: v.readyAt - v.at })) });
        await elsewhere(() => js(`history.back()`));

        // Two it answers: what the site says about itself.
        await ready('/about', '[data-ui="member-page"] .block-text');
        await js(`(() => { const a = document.createElement('a'); a.href = '/terms'; document.querySelector('main').append(a); a.click(); a.remove(); })()`);
        await until(`location.pathname === '/terms' && document.querySelector('[data-ui="member-page"] .block-text')`, 5000);
        await sleep(450);
        const terms = await records();
        check(S, 'About → Terms crossfades once, unique names', ranOne(terms)?.vt === 'forward' && unique(ranOne(terms).old) && unique(ranOne(terms).new), terms.map((v) => ({ vt: v.vt, ready: v.ready })));

        // From a page this app does answer, and back to it.
        await ready('/people', `[data-ui="people-list"] a`);
        const from = await elsewhere(() => js(`(() => { const a = document.createElement('a'); a.href = '${here}'; document.querySelector('main').append(a); a.click(); a.remove(); })()`));
        check(S, 'a move from People to a page this app doesn’t answer crossfades once, People shown until the answer', from.path === here && from.blank === 0 && from.focus && ranOne(from.vts)?.vt === 'forward' && unique(ranOne(from.vts).old) && unique(ranOne(from.vts).new), { ...from, vts: from.vts.map((v) => ({ vt: v.vt, ready: v.ready })) });

        await ready(here, `[data-ui="not-here-yet"]`);
        await media({ reduce: true });
        const plainly = await elsewhere(toThere);
        check(S, 'and with reduced motion without one', plainly.path === there && plainly.vts.length === 0, plainly);
        await media();

        // ---------- The picture into the viewer, and back ----------
        await ready(`/feed-posts/${pictured.object.id}`, `${ui('item-view')}[data-whole] [data-ui="media-open"]`);
        await clickOn(`[data-ui="item-view"] [data-ui="media-open"]`);
        await until(`${ui('media-viewer')}?.open`, 8000);
        await sleep(450);
        const grew = (await records()).at(-1);
        await key('Escape');
        await until(`!${ui('media-viewer')}`, 5000);
        await sleep(450);
        const shrank = (await records()).at(-1);
        const back = await js(`document.activeElement?.dataset.ui`);
        check(S, 'a picture grows into the viewer and Escape puts it back, focus on the picture', grew?.ready === 'ok' && has(grew.old, 'vt-media') && has(grew.new, 'vt-media') && shrank !== grew && shrank?.ready === 'ok' && has(shrank.new, 'vt-media') && back === 'media-open', { grew: grew && { old: grew.old, new: grew.new, ready: grew.ready }, shrank: shrank && { new: shrank.new, ready: shrank.ready }, focus: back });

        // ---------- A profile's sections ----------
        await ready(`/people/${profile}`, `${ui('profile-header')} && ${ui('feed')}`);
        const tab = (s) => `[data-ui="profile-sections"] a[data-section="${s}"]`;
        // Once to bring the section's code, then measured.
        await clickOn(tab('about'));
        await until(`location.pathname.endsWith('/about') && document.querySelector('.profile-section:not(:empty)')`, 8000);
        await clickOn(tab('timeline'));
        await until(`!!${ui('feed')}?.offsetParent`, 8000);
        await sleep(450);
        await js(`window.__vts.length = 0; window.__header = ${ui('profile-header')}`);
        await clickOn(tab('about'));
        await midShot(send, 'section', 40);
        await until(`location.pathname.endsWith('/about') && document.querySelector('.profile-section:not(:empty)')`, 8000);
        await sleep(450);
        const about = await records();
        const same = await js(`${ui('profile-header')} === window.__header`);
        check(S, 'Timeline → About keeps the header the same element and slides the section, the header named on both sides', same && ranOne(about)?.vt === 'section forward' && has(ranOne(about).old, 'vt-header') && has(ranOne(about).new, 'vt-header') && unique(ranOne(about).old) && unique(ranOne(about).new), { same, vts: about });
        await js(`window.__vts.length = 0`);
        await clickOn(tab('timeline'));
        await until(`!!${ui('feed')}?.offsetParent`, 8000);
        await sleep(450);
        const timeline = await records();
        check(S, 'and back to Timeline slides the other way', ranOne(timeline)?.vt === 'section back', timeline.map((v) => ({ vt: v.vt, ready: v.ready })));

        // An added tab is a section as the page's own are, and so are the parts of an event's page.
        {
            const added = await api('POST', `/profiles/${profile}/tabs`, { name: 'Added', kind: 'posts.list' }, me.token);
            const meetup = await api('POST', '/events', { title: 'Meetup of the transitions check', body_html: '<p>Come along.</p>', starts_at: '2027-02-01T18:00:00Z', timezone: 'UTC' }, me.token);
            for (const [name, path, ui_, to, there, here] of [
                ['an added tab', `/people/${profile}`, 'profile', added.id, '[data-ui="profile-tab"]', '[data-ui="feed"]'],
                ['an event’s Attendees', `/events/${meetup.id}`, 'event', 'attendees', '.block-attendees', '[data-ui="item-view"]'],
            ]) {
                const link = (id) => `[data-ui="${ui_}-sections"] a[data-section="${id}"]`;
                const first = ui_ === 'event' ? 'details' : 'timeline';
                await ready(path, `document.querySelector('${link(to)}') && document.querySelector('${here}')`);
                // Once to bring its code and its list, then measured.
                await clickOn(link(to));
                await until(`document.querySelector('${there}')`, 8000);
                await clickOn(link(first));
                await until(`document.querySelector('${here}')?.offsetParent`, 8000);
                await sleep(450);
                await js(`window.__vts.length = 0; window.__header = ${ui(`${ui_}-header`)}`);
                await clickOn(link(to));
                await until(`document.querySelector('${there}')`, 8000);
                await sleep(450);
                const ran = await records();
                const kept = await js(`${ui(`${ui_}-header`)} === window.__header`);
                await js(`window.__vts.length = 0`);
                await clickOn(link(first));
                await until(`document.querySelector('${here}')?.offsetParent`, 8000);
                await sleep(450);
                const back = await records();
                check(S, `${name}: slides in under the same header and back, once each`, kept && ranOne(ran)?.vt === 'section forward' && has(ranOne(ran).old, 'vt-header') && has(ranOne(ran).new, 'vt-header') && unique(ranOne(ran).old) && unique(ranOne(ran).new) && ranOne(back)?.vt === 'section back', { kept, ran: ran.map((v) => ({ vt: v.vt, ready: v.ready, old: v.old, new: v.new })), back: back.map((v) => ({ vt: v.vt, ready: v.ready })) });
            }
            await api('DELETE', `/profiles/${profile}/tabs/${added.id}`, undefined, me.token);
            await api('DELETE', `/events/${meetup.id}`, undefined, me.token);
            await ready(`/people/${profile}`, `${ui('profile-header')} && ${ui('feed')}`);
            await clickOn(tab('about'));
            await until(`location.pathname.endsWith('/about') && document.querySelector('.profile-section:not(:empty)')`, 8000);
            await clickOn(tab('timeline'));
            await until(`!!${ui('feed')}?.offsetParent`, 8000);
            await sleep(450);
        }

        // A press while one animates (the browser gives it to <html> until it ends) ends it and reaches the page.
        await js(`window.__vts.length = 0`);
        await clickOn(tab('about'));
        const midway = await js(`!!window.__vts[0] && window.__vts[0].ready === 'ok' && window.__vts[0].done === null`);
        await clickOn(tab('timeline'));
        const landed = await until(`location.pathname === '/people/${profile}' && !!${ui('feed')}?.offsetParent`, 3000);
        check(S, 'a press while a transition animates ends it and reaches the page (About, then Timeline at once)', midway && landed, { midway, landed, at: await js('location.pathname'), vts: (await records()).map((v) => ({ vt: v.vt, ready: v.ready, done: v.done })) });

        // ---------- A person's row → their profile, and Back ----------
        await ready('/people', `${ui('person')}`);
        const row = await js(`(() => { const r = [...document.querySelectorAll('[data-ui="person"]')].find((r) => r.querySelector('.person-name')); r.scrollIntoView({ block: 'center' }); return r.dataset.id; })()`);
        await sleep(200);
        await clickOn(`[data-ui="person"][data-id="${row}"] .person-name`);
        await until(`${ui('profile-header')}`, 8000);
        await sleep(450);
        const toProfile = await records();
        await js(`window.__vts.length = 0; history.back()`);
        await until(`document.querySelector('[data-ui="person"][data-id="${row}"]')`, 8000);
        await sleep(450);
        const toRow = await records();
        // A profile drawn only after the server answers starts from its placeholder: it crossfades in, unmorphed.
        const morphed = toProfile.some((v) => v.ready === 'ok' && has(v.old, 'vt-face', 'vt-name') && has(v.new, 'vt-face', 'vt-name'));
        check(S, 'a person’s row → their profile: a transition, the row’s picture and name into the header’s when the profile is drawn in its picture', toProfile.length >= 1 && toProfile.every((v) => v.ready === 'ok' || v.ready === 'AbortError') && toProfile.every((v) => unique(v.old) && unique(v.new)), { morphed, vts: toProfile.map((v) => ({ vt: v.vt, ready: v.ready, old: v.old, new: v.new })) });
        check(S, 'and Back morphs the header into the same row', ranOne(toRow)?.vt === 'back' && has(ranOne(toRow).old, 'vt-face', 'vt-name') && has(ranOne(toRow).new, 'vt-face', 'vt-name') && unique(ranOne(toRow).old) && unique(ranOne(toRow).new), toRow.map((v) => ({ vt: v.vt, ready: v.ready, old: v.old, new: v.new })));
        // The profile again by its row, now that this tab holds it: drawn in the transition's picture, it morphs.
        await js(`window.__vts.length = 0`);
        await clickOn(`[data-ui="person"][data-id="${row}"] .person-name`);
        await until(`${ui('profile-header')}`, 8000);
        await sleep(450);
        const again = await records();
        const held = ranOne(again);
        check(S, 'to a profile this tab holds, the row’s picture and name morph into the header’s', held?.vt === 'forward' && has(held.old, 'vt-face', 'vt-name') && has(held.new, 'vt-face', 'vt-name') && unique(held.old) && unique(held.new), again.map((v) => ({ vt: v.vt, ready: v.ready, old: v.old, new: v.new })));

        // ---------- A group's card → the group: its cover into the header's, and Back ----------
        {
            const covered = await api('POST', '/groups', { display_name: 'A covered group' }, me.token);
            // Processed before it is used: a card shows a cover once its size is known.
            const upload = async (rgb) => {
                const form = new FormData();
                form.append('file', new Blob([await png(640, 360, rgb)], { type: 'image/png' }), 'cover.png');
                const { id } = await fetch(API + '/uploads', { method: 'POST', headers: { authorization: `Bearer ${me.token}` }, body: form }).then((r) => r.json());
                for (let i = 0; i < 60 && (await api('GET', `/media/${id}`, undefined, me.token)).state !== 'ready'; i++) await sleep(100);
                return id;
            };
            await api('PUT', `/profiles/${covered.id}/cover`, { media_id: await upload([120, 60, 160]) }, me.token);
            const card = `[data-ui="group-card"][data-id="${covered.id}"]`;
            const open = async () => {
                await js(`window.__vts.length = 0`);
                await clickOn(`${card} a.name`);
                await until(`${ui('group-header')}?.querySelector('.page-cover img')`, 8000);
                await sleep(450);
                return records();
            };
            const leave = async () => {
                await js(`window.__vts.length = 0; history.back()`);
                await until(`document.querySelector('${card}')`, 8000);
                await sleep(450);
                return records();
            };
            const said = (vts) => vts.map((v) => ({ vt: v.vt, ready: v.ready, old: v.old, new: v.new }));
            await ready('/groups', card);
            await open();
            const returned = ranOne(await leave());
            const opened = await open();
            const o = ranOne(opened);
            check(S, 'a group’s card → a group this tab holds: its cover and name morph into the header’s', o?.vt === 'forward' && has(o.old, 'vt-media', 'vt-name') && !has(o.old, 'vt-face') && has(o.new, 'vt-media', 'vt-name') && unique(o.old) && unique(o.new), said(opened));
            check(S, 'and Back morphs the header’s cover into the same card', returned?.vt === 'back' && has(returned.old, 'vt-media', 'vt-name') && has(returned.new, 'vt-media', 'vt-name') && unique(returned.old) && unique(returned.new), returned && said([returned]));
            // Its cover changed on itself (profiles/cover-button.tsx): one crossfade, once the new picture is loaded.
            const recover = async () => {
                const before = await js(`${ui('group-header')}.querySelector('.page-cover img').src`);
                // Whether the new picture was loaded in the very moment it was put on the page.
                await js(`(() => { window.__put = null; const img = () => ${ui('group-header')}?.querySelector('.page-cover img');
                    new MutationObserver((_, o) => { const i = img(); if (i && i.src !== ${JSON.stringify(before)}) { window.__put = performance.getEntriesByName(i.src).some((r) => r.responseEnd > 0 && r.responseEnd <= performance.now()); o.disconnect(); } }).observe(document.body, { subtree: true, childList: true, attributes: true }); })()`);
                const bytes = (await png(640, 360, [40, 140, 90])).toString('base64');
                await js(`(() => { window.__vts.length = 0; const b = atob('${bytes}'); const a = new Uint8Array(b.length); for (let i = 0; i < b.length; i++) a[i] = b.charCodeAt(i);
                    const dt = new DataTransfer(); dt.items.add(new File([a], 'cover.png', { type: 'image/png' }));
                    const input = ${ui('cover-change-file')}; input.files = dt.files; input.dispatchEvent(new Event('change')); })()`);
                await until(ui('cover-crop-stage'), 8000);
                await sleep(300);
                await clickOn('[data-ui="cover-crop-apply"]');
                const put = await until(`window.__put !== null`, 12000);
                const drawn = await js(`window.__put`);
                await sleep(450);
                return { put, drawn, vts: await records() };
            };
            await until(ui('cover-change'), 8000);
            const changed = await recover();
            await media({ reduce: true });
            const calm = await recover();
            await media({});
            check(S, 'a cover changed on itself crossfades in place once, its new picture already loaded, and at once with reduced motion', changed.drawn && changed.vts.length === 1 && changed.vts[0].vt === 'same' && unique(changed.vts[0].old) && unique(changed.vts[0].new) && calm.put && calm.drawn && calm.vts.length === 0, { drawn: changed.drawn, calm: calm.drawn, vts: said(changed.vts), reduced: said(calm.vts) });
            // The same card once its group has no cover: the first letter moves to the header's, nothing left over.
            await api('DELETE', `/profiles/${covered.id}/cover`, undefined, me.token);
            await ready('/groups', card);
            await js(`window.__vts.length = 0`);
            await clickOn(`${card} a.name`);
            await until(ui('group-header'), 8000);
            await sleep(450);
            const bare = await records();
            check(S, 'and without a cover its first letter is what moves', bare.length > 0 && bare.every((v) => !has(v.old, 'vt-media') && unique(v.old) && unique(v.new)) && has(bare[0].old, 'vt-face', 'vt-name'), said(bare));
            await api('DELETE', `/groups/${covered.id}`, undefined, me.token);
            // An event's card: its cover into its page's header, though the event has a picture of its own too.
            const meeting = await api('POST', '/events', { title: 'A covered meeting', body_html: '<p>With a picture.</p>', starts_at: new Date(Date.now() + 7 * 864e5).toISOString(), timezone: 'UTC', cover_media_id: await upload([30, 120, 90]), media_ids: [await upload([200, 120, 40])] }, me.token);
            const event = `.content-card[data-id="${meeting.id}"]`;
            await ready('/events', event);
            await clickOn(`${event} .content-card-title a`);
            await until(`document.querySelector('.page-head[data-subject] .page-cover img')`, 8000);
            await sleep(450);
            const goBack = async () => {
                await js(`window.__vts.length = 0; history.back()`);
                await until(`document.querySelector('${event}')`, 8000);
                await sleep(450);
            };
            await goBack();
            const home = ranOne(await records());
            // Which of the event's pictures was named, seen in any frame of the move.
            await js(`window.__vts.length = 0; window.__named = new Set(); (function look() { if (!window.__named) return; for (const i of document.querySelectorAll('main .page-cover img, main [data-ui="item-view"] img')) if (i.dataset.vt === 'media') window.__named.add(!!i.closest('.page-cover')); requestAnimationFrame(look); })()`);
            await clickOn(`${event} .content-card-title a`);
            await until(`document.querySelector('.page-head[data-subject] .page-cover img')`, 8000);
            await sleep(450);
            const there = ranOne(await records());
            const named = await js(`(() => { const n = [...window.__named]; delete window.__named; return n; })()`);
            check(S, 'an event’s card → its page and Back: its cover and title morph into the header’s, not into the event’s own picture', [there, home].every((v) => v && has(v.old, 'vt-media', 'vt-title') && has(v.new, 'vt-media', 'vt-title') && unique(v.old) && unique(v.new)) && named.join() === 'true', { named, vts: said([there, home].filter(Boolean)) });
            await api('DELETE', `/events/${meeting.id}`, undefined, me.token);
        }

        // ---------- Settings: vertical desktop menu stays pinned and slides vertically; mobile drills in ----------
        {
            await viewport(1280, 800);
            await ready('/settings/account', `[data-ui="settings-list"] a[data-section="account"][aria-current="page"]`);
            await clickOn(`[data-ui="settings-list"] a[data-section="security"]`);
            await until(`location.pathname === '/settings/security' && document.querySelector('[data-ui="settings-list"] a[data-section="security"][aria-current="page"]')`, 8000);
            await sleep(450);
            await clickOn(`[data-ui="settings-list"] a[data-section="account"]`);
            await until(`location.pathname === '/settings/account'`, 8000);
            await sleep(450);
            await js(`window.__vts.length = 0`);
            const beforeY = await js(`parseFloat(getComputedStyle(document.querySelector('[data-ui="settings-list"] .nav-indicator')).getPropertyValue('--ind-y'))`);
            await clickOn(`[data-ui="settings-list"] a[data-section="security"]`);
            await until(`location.pathname === '/settings/security'`, 8000);
            await sleep(450);
            const down = ranOne(await records());
            const afterY = await js(`parseFloat(getComputedStyle(document.querySelector('[data-ui="settings-list"] .nav-indicator')).getPropertyValue('--ind-y'))`);
            await js(`window.__vts.length = 0`);
            await clickOn(`[data-ui="settings-list"] a[data-section="account"]`);
            await until(`location.pathname === '/settings/account'`, 8000);
            await sleep(450);
            const up = ranOne(await records());
            check(
                S,
                'desktop Settings keeps its vertical nav pinned, glides the indicator down/up, and slides the pane vertically',
                down?.vt === 'section forward vertical' && up?.vt === 'section back vertical' && has(down.old, 'vt-settings-nav') && has(down.new, 'vt-settings-nav') && unique(down.old) && unique(down.new) && Number.isFinite(beforeY) && Number.isFinite(afterY) && afterY > beforeY,
                { down: down && { vt: down.vt, old: down.old, new: down.new }, up: up && { vt: up.vt }, beforeY, afterY },
            );
        }

        // ---------- The messenger on a phone: a conversation slides in from its row, and back ----------
        {
            const theirs = (await api('GET', '/me', undefined, other.token)).active_profile_id;
            const talk = await api('POST', '/conversations', { member_ids: [theirs], text: 'A message of the transitions check' }, me.token);
            await viewport(390, 844);
            await ready('/messages', `[data-ui="conversation-row"][data-id="${talk.id}"]`);
            await clickOn(`[data-ui="conversation-row"][data-id="${talk.id}"] a`);
            await until(`${ui('thread')}`, 8000);
            await sleep(450);
            const into = await records();
            await js(`window.__vts.length = 0; history.back()`);
            await until(`document.querySelector('[data-ui="conversation-row"][data-id="${talk.id}"]')`, 8000);
            await sleep(450);
            const out = await records();
            const slide = (vts, way) => vts.some((v) => v.ready === 'ok') && vts.every((v) => v.vt === way && (v.ready === 'ok' || v.ready === 'AbortError') && !has(v.old, 'vt-face') && !has(v.old, 'vt-inbox'));
            check(S, 'on a phone a conversation slides in from the inbox and back, the page alone (no part named)', slide(into, 'forward') && slide(out, 'back'), { into: into.map((v) => ({ vt: v.vt, ready: v.ready, old: v.old })), out: out.map((v) => ({ vt: v.vt, ready: v.ready, old: v.old })) });
            await viewport(1280, 800);
            await ready('/messages', `[data-ui="conversation-row"][data-id="${talk.id}"]`);
            await clickOn(`[data-ui="conversation-row"][data-id="${talk.id}"] a`);
            await until(`${ui('thread')}`, 8000);
            await sleep(450);
            const wide = await records();
            check(S, 'side by side the inbox stays and the pane crossfades', wide.some((v) => v.ready === 'ok') && wide.every((v) => (v.ready === 'ok' || v.ready === 'AbortError') && has(v.old, 'vt-inbox', 'vt-pane') && unique(v.old) && (!v.new || unique(v.new))), wide.map((v) => ({ vt: v.vt, ready: v.ready, old: v.old, new: v.new })));
        }

        // ---------- Threads: side by side the channels, or every group's list, stay; on a phone each slides in ----------
        {
            const group = await api('POST', '/groups', { display_name: 'Threads of the transitions check' }, me.token);
            const channel = await api('POST', '/threads/channels', { context_id: group.id, slug: 'general', name: 'General' }, me.token);
            const message = await api('POST', `/threads/channels/${channel.id}/messages`, { body_html: '<p>A thread of the transitions check</p>' }, me.token);
            const path = `/groups/${group.id}/threads`;
            const open = `[data-ui="channel"] [data-id="${message.id}"] [data-ui="message-replies"]`;
            await viewport(1440, 900);
            await ready(`${path}/${channel.id}`, open);
            await clickOn(open);
            await until(`${ui('thread')}`, 8000);
            await sleep(450);
            const wide = await records();
            check(S, 'side by side the channels stay and the thread crossfades in', wide.some((v) => v.ready === 'ok') && wide.every((v) => (v.ready === 'ok' || v.ready === 'AbortError') && has(v.old, 'vt-channels', 'vt-channel', 'vt-thread') && unique(v.old) && (!v.new || unique(v.new))), wide.map((v) => ({ vt: v.vt, ready: v.ready, old: v.old })));
            await viewport(390, 844);
            await ready(path, `[data-ui="channel-link"][data-id="${channel.id}"]`);
            await clickOn(`[data-ui="channel-link"][data-id="${channel.id}"]`);
            await until(`document.querySelector('${open}')`, 8000);
            await sleep(450);
            const into = await records();
            await js(`window.__vts.length = 0; history.back()`);
            await until(`location.pathname === '${path}'`, 8000);
            await sleep(450);
            const out = await records();
            const slide = (vts, way) => vts.some((v) => v.ready === 'ok') && vts.every((v) => v.vt === way && (v.ready === 'ok' || v.ready === 'AbortError') && !has(v.old, 'vt-channels') && !has(v.old, 'vt-channel'));
            check(S, 'on a phone a channel slides in from the list and back, the page alone (no part named)', slide(into, 'forward') && slide(out, 'back'), { into: into.map((v) => ({ vt: v.vt, ready: v.ready, old: v.old })), out: out.map((v) => ({ vt: v.vt, ready: v.ready, old: v.old })) });

            const row = `[data-ui="thread-row"][data-id="${message.id}"] a`;
            await viewport(1440, 900);
            await ready('/threads', row);
            await clickOn(row);
            await until(`${ui('thread')}`, 8000);
            await sleep(450);
            const beside = await records();
            check(S, "every group's threads: the list stays and the thread crossfades in", beside.some((v) => v.ready === 'ok') && beside.every((v) => (v.ready === 'ok' || v.ready === 'AbortError') && has(v.old, 'vt-channels', 'vt-thread') && unique(v.old) && (!v.new || unique(v.new))), beside.map((v) => ({ vt: v.vt, ready: v.ready, old: v.old })));
            await ready('/threads', row);
            await clickOn('[data-ui="list-display-trigger"]');
            const compact = '[data-ui="list-display"] [data-name="view"] [data-ui="list-views-choice"][data-value="compact"]';
            await until(`document.querySelector('${compact}')`, 8000);
            await sleep(300);
            await js(`window.__vts.length = 0`);
            await clickOn(compact);
            await until(`document.querySelector('.tall')?.dataset.view === 'compact'`, 8000);
            await sleep(450);
            const view = await records();
            await js(`localStorage.removeItem('una.threads.view')`);
            check(S, "the list's view: the list alone crossfades, once", view.length === 1 && view[0].ready === 'ok' && view[0].vt === 'same list' && has(view[0].old, 'vt-channels') && !has(view[0].old, 'vt-thread') && unique(view[0].old) && unique(view[0].new), view.map((v) => ({ vt: v.vt, ready: v.ready, old: v.old })));
            await viewport(390, 844);
            await ready('/threads', row);
            await clickOn(row);
            await until(`${ui('thread')}`, 8000);
            await sleep(450);
            const opened = await records();
            await js(`window.__vts.length = 0; history.back()`);
            await until(`location.pathname === '/threads'`, 8000);
            await sleep(450);
            const closed = await records();
            check(S, 'on a phone a thread slides in from the list and back', slide(opened, 'forward') && slide(closed, 'back'), { opened: opened.map((v) => ({ vt: v.vt, ready: v.ready, old: v.old })), closed: closed.map((v) => ({ vt: v.vt, ready: v.ready, old: v.old })) });
            await viewport(1280, 800);
        }

        // ---------- A post kept for later (docs/web-offline.md, "The outbox") ----------
        // Its first try gets no answer (dropped, as a network gone would): the composer closes and the pending card
        // fades in at the top, as a new post does (`same list`); once a later try is answered, the server's card takes
        // its place with no transition at all.
        if (alone) {
            // The feed and its composer are at /feed: a member's / is their dashboard (layout_home_pages).
            await ready('/feed', '[data-ui="compose-open"]');
            // Posted once the tab streams: through the sync worker where the build has one, whose outbox tries again by
            // itself (made before it joined, the page would send it itself). A build without the worker sends it from
            // the page (app/send.ts `queue`), and one that got no answer waits there for Try again, which the person
            // presses.
            const joined = await until(`document.querySelector('.live-dot.live')`, 15_000);
            const viaWorker = await js(`!!document.querySelector('meta[name="una-sync-worker"]')`);
            const text = `Kept for later ${Date.now()}`;
            let dropping = true;
            const restore = alone('Fetch.requestPaused', (p) =>
                void send(dropping && p.request.method === 'POST' ? 'Fetch.failRequest' : 'Fetch.continueRequest', dropping && p.request.method === 'POST' ? { requestId: p.requestId, errorReason: 'ConnectionReset' } : { requestId: p.requestId }),
            );
            await send('Fetch.enable', { patterns: [{ urlPattern: '*/api/v1/feed-posts' }] });
            await clickOn('[data-ui="compose-open"]');
            await until(`${ui('editor-text')}`, 8000);
            await js(`${ui('editor-text')}.focus()`);
            await send('Input.insertText', { text });
            await clickOn('[data-ui="compose-submit"]');
            const pendingShown = await until(`[...document.querySelectorAll('[data-ui="feed-pending"]')].some((c) => c.textContent.includes(${JSON.stringify(text)}))`, 10_000);
            await sleep(400);
            const appeared = await records();
            await js(`window.__vts.length = 0`);
            dropping = false;
            if (!viaWorker) await clickOn('[data-ui="pending-retry"]');
            const replaced = await until(`!${ui('feed-pending')} && [...document.querySelectorAll('[data-ui="feed-card"]')].some((c) => c.textContent.includes(${JSON.stringify(text)}))`, 15_000);
            await sleep(300);
            const swapped = await records();
            await send('Fetch.disable');
            restore();
            check(S, 'a post kept for later fades in at the top as a new one does (one transition, same list), unique names', joined && pendingShown && ranOne(appeared)?.vt === 'same list' && unique(ranOne(appeared)?.old) && unique(ranOne(appeared)?.new), { joined, viaWorker, pendingShown, vts: appeared.map((v) => ({ vt: v.vt, ready: v.ready })) });
            check(S, 'and the server’s card takes its place with no transition', replaced && swapped.length === 0, { replaced, vts: swapped.map((v) => v.vt) });
            const made = (await api('GET', `/profiles/${profile}/timeline?limit=10`, undefined, me.token)).items.find((a) => (a.object.card?.body_html ?? '').includes(text));
            if (made) await api('DELETE', `/feed-posts/${made.object.id}`, undefined, me.token);
        }

        // ---------- The detail pane beside a list (desktop/pane.tsx), in a wide window ----------
        {
            await viewport(1440, 900);
            const layer = `performance.getEntriesByName('una-desktop').length > 0 && !!document.querySelector('[data-ui="desktop-layer"]')`;
            const inPane = (id) => `${ui('detail-pane')}?.querySelector('[data-ui="item-view"][data-id="${id}"]')`;
            const address = () => js(`({ path: location.pathname, pane: new URLSearchParams(location.search).get('pane'), entries: history.length })`);
            const itemPath = `/posts/${article.id}`;
            await ready(`/people/${profile}`, cardOf(article.id));
            const loaded = await until(layer, 10000);
            const was = await address();
            await clickOn(`${cardOf(article.id)} .card-title a`);
            const shown = await until(inPane(article.id), 8000);
            await sleep(450);
            const opening = await records();
            const at = await address();
            const o = ranOne(opening);
            check(S, 'in a wide window a card’s title opens its item in the pane beside the list, the list’s address kept, no history entry', loaded && !!shown && at.path === was.path && at.pane === itemPath && at.entries === was.entries && !!(await js(`!!document.querySelector('${cardOf(article.id)}')`)), { loaded, was, at });
            check(S, 'opening it is one transition (same, pane): the card into the item, the list still, unique names', o?.vt === 'same pane' && has(o.old, 'vt-detail', 'vt-list') && has(o.new, 'vt-detail', 'vt-detail-pane', 'vt-list') && unique(o.old) && unique(o.new), opening.map((v) => ({ vt: v.vt, ready: v.ready, old: v.old, new: v.new })));
            const into = await js(`document.activeElement?.dataset.ui`);
            await js(`window.__vts.length = 0`);
            await key('Escape');
            const closed = await until(`!${ui('detail-pane')}`, 5000);
            await sleep(450);
            const closing = ranOne(await records());
            const after = await address();
            const backTo = await js(`document.activeElement?.closest('[data-ui="feed-card"]')?.dataset.item ?? null`);
            check(S, 'Escape closes it, the item back into its card as one transition, focus back on the link it was opened from', closed && into === 'detail-pane' && after.pane === null && after.entries === was.entries && closing?.vt === 'same pane' && has(closing.old, 'vt-detail') && has(closing.new, 'vt-detail') && unique(closing.old) && unique(closing.new) && backTo === article.id, { into, after, backTo, closing: closing && { old: closing.old, new: closing.new } });

            // A notification about the item opens it beside the notifications.
            await api('POST', `/content/${article.id}/comments`, { body: 'A comment of the pane check' }, other.token);
            let note = null;
            for (let i = 0; i < 50 && !note; i++, await sleep(200)) note = (await api('GET', '/notifications?limit=10', undefined, me.token)).items.find((n) => n.kind === 'social.comment' && n.item?.id === article.id);
            const row = `[data-ui="notification"] a[href^="${itemPath}"]`;
            await ready('/notifications', row);
            await until(layer, 10000);
            await clickOn(row);
            const noted = await until(inPane(article.id), 8000);
            await sleep(450);
            const fromRow = ranOne(await records());
            const there = await address();
            check(S, 'a notification opens what it is about in the pane beside the notifications, the row into the item', !!noted && there.path === '/notifications' && there.pane?.startsWith(itemPath) && fromRow?.vt === 'same pane' && has(fromRow.old, 'vt-detail') && has(fromRow.new, 'vt-detail') && unique(fromRow.old) && unique(fromRow.new), { there, vts: fromRow && { old: fromRow.old, new: fromRow.new } });
            await clickOn(`[data-ui="detail-close"]`);
            await until(`!${ui('detail-pane')}`, 5000);

            // Its address opens it again (a reload, Back to the list), and a narrow window shows the item's own page.
            await go(`/people/${profile}?pane=${encodeURIComponent(itemPath)}`);
            const reopened = await until(inPane(article.id), 10000);
            await viewport(1000, 800);
            const narrowed = await until(`location.pathname === '${itemPath}' && !location.search && document.querySelector('main [data-ui="item-view"][data-id="${article.id}"]') && !${ui('detail-pane')}`, 8000);
            check(S, 'the pane’s address opens it again, and in a narrow window it is the item’s own page instead', !!reopened && !!narrowed, { reopened: !!reopened, narrowed: !!narrowed, at: await js('location.pathname + location.search') });

            // An event there has no page header over it: its chat's button is with it.
            const gathering = await api('POST', '/events', { title: 'An event of the pane', body_html: '<p>Come along.</p>', starts_at: '2027-02-02T18:00:00Z', timezone: 'UTC' }, me.token);
            await viewport(1440, 900);
            await go(`/people/${profile}?pane=${encodeURIComponent(`/events/${gathering.id}`)}`);
            await until(inPane(gathering.id), 10000);
            const chat = await until(`${ui('detail-pane')}?.querySelector('[data-ui="event-chat"]')`, 5000);
            check(S, 'an event in the pane has its chat for its organizer', !!chat, !!chat);
            await api('DELETE', `/events/${gathering.id}`, undefined, me.token);

            // An item an admin put beside every article (`from_path`), first in its page, isn't the one its address names.
            await ready(`/people/${profile}`, cardOf(article.id));
            await js(`window.__fetch = window.fetch; window.fetch = async (what, how) => {
                const answer = await window.__fetch(what, how);
                if (!String(what?.url ?? what).includes('/layout/resolve')) return answer;
                const page = await answer.json();
                const like = page.cells.flatMap((c) => c.blocks).find((b) => b.from_path);
                page.cells.unshift({ name: 'side', blocks: [{ ...like, from_path: false, data: { ...like.data, id: '1', title: 'Beside it' } }] });
                window.__beside = true;
                return new Response(JSON.stringify(page), { status: 200, headers: { 'content-type': 'application/json' } });
            }`);
            await clickOn(`${cardOf(article.id)} .card-title a`);
            await until(`window.__beside && ${ui('detail-pane')}?.querySelector('[data-ui="item-view"]')`, 8000);
            await sleep(450);
            const named = await js(`({ beside: !!window.__beside, id: ${ui('detail-pane')}?.querySelector('[data-ui="item-view"]')?.dataset.id ?? null })`);
            check(S, 'the pane shows the item its address names, not one an admin put beside it', named.beside && named.id === article.id, named);

            // Reduced motion: the pane opens and closes with no transition.
            await viewport(1440, 900);
            await media({ reduce: true });
            await ready(`/people/${profile}`, cardOf(article.id));
            await until(layer, 10000);
            await clickOn(`${cardOf(article.id)} .card-title a`);
            const plain = await until(inPane(article.id), 8000);
            await key('Escape');
            const shut = await until(`!${ui('detail-pane')}`, 5000);
            await sleep(300);
            const none = await records();
            await media();
            check(S, 'with reduced motion the pane opens and closes with no transition', !!plain && shut && none.length === 0, none.map((v) => v.vt));
            await viewport(1280, 800);
        }

        // ---------- Reduced motion: none, and focus where it is with them ----------
        await media({ reduce: true });
        const still = [];
        for (let i = 0; i < 5; i++) still.push(await cardAndBack());
        await media();
        check(S, 'with reduced motion no transition runs', still.every((r) => r.opened.vts.length === 0 && r.back.vts.length === 0), still.map((r) => [r.opened.vts.length, r.back.vts.length]));
        check(S, 'focus after the item opens and after Back is where it is without transitions', first.opened.focus === still[0].opened.focus && first.back.focus === still[0].back.focus, { with: [first.opened.focus, first.back.focus], without: [still[0].opened.focus, still[0].back.focus] });

        // ---------- The discussions list's views (docs/list-navigation.md): a change swaps in place, no transition ----------
        const theirTalk = await api('POST', '/discussions', { title: 'Another member’s discussion of the transitions check', body_html: '<p>Its body.</p>' }, other.token);
        const myTalk = await api('POST', '/discussions', { title: 'A discussion of the transitions check', body_html: '<p>Its body.</p>' }, me.token);
        await ready('/discussions', '[data-ui="list-display-trigger"]');
        // A row is its author's avatar (--avatar-md) and two lines exactly as tall, in both densities; its replies are a
        // link to them beside the votes, and it has no menu button: its link is copied from its menu (right-click).
        const rowShape = () => js(`(() => {
            const r = document.querySelector('.discussion-rows .discussion-row');
            const h = (s) => r.querySelector(s)?.getBoundingClientRect().height ?? -1;
            const want = parseFloat(getComputedStyle(r).getPropertyValue('--avatar-md'));
            const avatar = h('.discussion-row-avatar :is(img, .avatar-monogram)');
            const lines = h('.discussion-row-top') + h('.discussion-row-meta');
            const replies = r.querySelector('.discussion-row-aside [data-ui="discussion-replies"]')?.getAttribute('href') ?? '';
            return { want, avatar, lines, replies, more: !!r.querySelector('.discussion-more, [data-ui="menu-trigger"]'), actions: ${actionShape()} };
        })()`);
        // Its votes and replies are one size, a mini control's (28 px, 24 compact): bordered pills, the votes with no
        // padding of their own around their buttons (they were 32 px, a mini button and 2 px all round).
        const actionShape = () => `(() => {
            const r = document.querySelector('.discussion-rows .discussion-row');
            const want = parseFloat(getComputedStyle(r).getPropertyValue('--control-xs'));
            const shape = (e, edge) => {
                if (!e) return null;
                const b = e.getBoundingClientRect();
                return { h: b.height, round: parseFloat(getComputedStyle(e).borderTopLeftRadius) >= b.height / 2, edge: getComputedStyle(e, edge).borderTopWidth };
            };
            const votes = shape(r.querySelector('[data-ui="score-capsule"]'), '::after');
            const replies = shape(r.querySelector('[data-ui="discussion-replies"]'), null);
            return { want, votes, replies, ok: [votes, replies].every((x) => x && Math.abs(x.h - want) < 0.5 && x.round && x.edge === '1px') };
        })()`;
        const shapes = {};
        for (const density of ['standard', 'compact']) {
            await js(`document.documentElement.dataset.density = '${density}'`);
            await sleep(100);
            shapes[density] = await rowShape();
        }
        await js(`delete document.documentElement.dataset.density`);
        const shaped = Object.values(shapes).every((x) => x.avatar === x.want && Math.abs(x.lines - x.want) < 0.5 && /^\/discussions\/\d+#comments$/.test(x.replies) && !x.more);
        check(S, 'a discussion row is its avatar (--avatar-md) and two lines as tall, in both densities, with its replies a link beside the votes and no menu button', shaped, shapes);
        check(S, 'a discussion row\'s votes and replies are bordered pills a mini control tall (28 px, 24 compact), before the list\'s controls come', Object.values(shapes).every((x) => x.actions.ok), Object.fromEntries(Object.entries(shapes).map(([k, x]) => [k, x.actions])));
        // Right-click on a row opens its menu, and Copy link copies the row's own address.
        // The rows' menu is the list's controls' code, loaded once the page is idle; until then a row is a link alone.
        await until(`document.querySelector('.discussion-rows .discussion-row[data-slot="menu-context-trigger"]')`, 8000);
        // Once they have, the live votes (the capsule the static one stood in for) are the same.
        const live = {};
        for (const density of ['standard', 'compact']) {
            await js(`document.documentElement.dataset.density = '${density}'`);
            await sleep(100);
            live[density] = await js(actionShape());
        }
        await js(`delete document.documentElement.dataset.density`);
        check(S, 'with the list\'s controls, a row\'s live votes are still bordered pills as tall as its replies', Object.values(live).every((x) => x.ok) && !!(await js(`!!document.querySelector('.discussion-rows .discussion-row [data-ui="vote-up"]')`)), live);
        await js(`window.__copied = null; navigator.clipboard.writeText = (t) => { window.__copied = t; return Promise.resolve(); }`);
        const rowAt = await js(`(() => { const r = document.querySelector('.discussion-rows .discussion-row .discussion-row-meta').getBoundingClientRect(); return [r.right - 4, r.y + r.height / 2]; })()`);
        const rowHref = await js(`document.querySelector('.discussion-rows .discussion-row-title a').getAttribute('href')`);
        await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: rowAt[0], y: rowAt[1] });
        await send('Input.dispatchMouseEvent', { type: 'mousePressed', x: rowAt[0], y: rowAt[1], button: 'right', clickCount: 1, buttons: 2 });
        await send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: rowAt[0], y: rowAt[1], button: 'right', clickCount: 1 });
        const menued = await until(`document.querySelector('[data-ui="context-menu"] [role="menuitem"]')?.textContent.trim() === 'Copy link'`, 4000);
        if (menued) await clickOn('[data-ui="context-menu"] [role="menuitem"]');
        const copied = await until(`window.__copied === location.origin + ${JSON.stringify(rowHref)}`, 4000);
        check(S, "right-click on a discussion row opens its menu, whose Copy link copies the row's address", menued && copied, { menued, copied: await js('window.__copied'), rowHref });
        await key('Escape');
        // The rest of the menu is the row's manage menu (`discussion_row`, Studio's): what the viewer may do there, by
        // the rules the writes check. A write reads the row again, so its menu says where it stands; Delete asks first.
        {
            const menuOf = async (id) => {
                const at = await js(`(() => { const r = document.querySelector('.discussion-rows .discussion-row[data-id="${id}"] .discussion-row-meta').getBoundingClientRect(); return [r.right - 4, r.y + r.height / 2]; })()`);
                await send('Input.dispatchMouseEvent', { type: 'mousePressed', x: at[0], y: at[1], button: 'right', clickCount: 1, buttons: 2 });
                await send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: at[0], y: at[1], button: 'right', clickCount: 1 });
                await until(`document.querySelector('[data-ui="context-menu"] [role="menuitem"]')`, 4000);
                return js(`[...document.querySelectorAll('[data-ui="context-menu"] [role="menuitem"]')].map((e) => e.textContent.trim())`);
            };
            // What una-rs offers `me` on a row, worded as the menu words it: Copy link, then the rest, Delete last. The
            // owner's rows have Pin, Lock and the others' Delete.
            const WORDS = {
                'social.favorite/favorite': 'Add to favorites',
                'social.favorite/favorited': 'Remove from favorites',
                'discussions.subscribe/subscribe': 'Subscribe',
                'discussions.subscribe/subscribed': 'Unsubscribe',
                'discussions.mark_read/mark_read': 'Mark as read',
                'social.edit/edit': 'Edit',
                'discussions.resolve/resolve': 'Mark as resolved',
                'discussions.resolve/resolved': 'Reopen',
                'discussions.pin/pin': 'Pin',
                'discussions.pin/pinned': 'Unpin',
                'discussions.lock/lock': 'Lock',
                'discussions.lock/locked': 'Unlock',
                'social.feature/feature': 'Feature',
                'social.feature/featured': 'Remove from featured',
                'social.report/report': 'Report',
                'social.delete/delete': 'Delete',
            };
            const offered = async (id) => {
                const actions = (await api('GET', `/discussions/${id}`, undefined, me.token)).actions ?? [];
                const words = actions.map((a) => WORDS[`${a.action}/${a.state}`] ?? `${a.action}/${a.state}`);
                return ['Copy link', ...words.filter((w) => w !== 'Delete'), ...words.filter((w) => w === 'Delete')];
            };
            const choose = (label) => js(`[...document.querySelectorAll('[data-ui="context-menu"] [role="menuitem"]')].find((e) => e.textContent.trim() === ${JSON.stringify(label)})?.click()`);
            const ownWant = await offered(myTalk.id);
            const theirWant = await offered(theirTalk.id);
            const ownMenu = await menuOf(myTalk.id);
            await key('Escape');
            const theirMenu = await menuOf(theirTalk.id);
            await js(`window.__vts.length = 0`);
            await choose('Subscribe');
            const followed = await until(`document.querySelector('[data-ui="toast"], .toast')`, 4000);
            await sleep(600);
            // The row crossfades into where it now stands, once, named alone on each side, and focus is back on it.
            const rowVts = await records();
            const unique = (names) => !!names && new Set(names).size === names.length;
            const faded =
                rowVts.length === 1 && rowVts[0].ready === 'ok' && rowVts[0].vt === 'same' && rowVts[0].old.includes('vt-row') && rowVts[0].new.includes('vt-row') && unique(rowVts[0].old) && unique(rowVts[0].new);
            const backOnRow = await js(`document.activeElement?.closest('.discussion-row')?.dataset.id === ${JSON.stringify(theirTalk.id)}`);
            check(S, 'a write from a row’s menu crossfades the row into where it now stands, once, with unique names, and focus is back on the row', faded && backOnRow, { vts: rowVts.map((v) => ({ vt: v.vt, ready: v.ready, old: v.old, new: v.new })), backOnRow });
            const afterMenu = await menuOf(theirTalk.id);
            await key('Escape');
            await menuOf(myTalk.id);
            await choose('Delete');
            const asked = await until(`document.querySelector('[data-ui="delete-confirm"]')`, 4000);
            if (asked) await clickOn('[data-ui="delete-confirm"]');
            const gone = await until(`!document.querySelector('.discussion-rows .discussion-row[data-id="${myTalk.id}"]')`, 6000);
            const managed =
                ownMenu.join('|') === ownWant.join('|') &&
                theirMenu.join('|') === theirWant.join('|') &&
                ['Edit', 'Unsubscribe', 'Delete'].every((w) => ownMenu.includes(w)) &&
                ['Subscribe', 'Mark as read'].every((w) => theirMenu.includes(w)) &&
                !!followed &&
                afterMenu.includes('Unsubscribe') &&
                asked &&
                gone;
            check(S, 'a row’s menu manages what the viewer may: theirs edits and deletes, another’s follows, reads and reports; a write is read back and Delete asks first', managed, { ownMenu, ownWant, theirMenu, theirWant, afterMenu, asked, gone });
            // Away and Back: the deleted row stays gone.
            await clickOn(`.discussion-rows .discussion-row[data-id="${theirTalk.id}"] .discussion-row-title a`);
            await until(`location.pathname === '/discussions/${theirTalk.id}'`, 6000);
            await sleep(400);
            await js('history.back()');
            await until(`location.pathname === '/discussions' && document.querySelector('.discussion-rows .discussion-row[data-id="${theirTalk.id}"]')`, 8000);
            await sleep(400);
            const stillGone = await js(`!document.querySelector('.discussion-rows .discussion-row[data-id="${myTalk.id}"]')`);
            check(S, 'a row deleted from its menu stays gone after opening another discussion and coming Back', stillGone, { stillGone });
        }
        // Every kind's rows (docs/web-frame.md, "Every kind's row actions"): the posts list's and the events list's menus
        // are what una-rs offers `me` on each row; a write crossfades the row in place, focus back on its title; Going
        // is read back and taken back; and a feed card's menu is what the feed offers on the item.
        await contentRowMenus({ api, js, until, check, send, sleep, key, clickOn, ready, records, me, other });
        // The list is the main column's last block: past its first page it reads on as its end is scrolled to, says how
        // many came, and keeps the site's footer aside while there is more (two people, as one may start 20 an hour).
        for (let i = 0; i < 22; i++) await api('POST', '/discussions', { title: `A discussion to scroll to, ${i + 1}`, body_html: '<p>Its body.</p>' }, i % 2 ? me.token : other.token);
        await ready('/discussions', '[data-ui="list-display-trigger"]');
        const rowsAt = () => js(`document.querySelectorAll('.discussion-rows .discussion-row').length`);
        const firstRows = await rowsAt();
        const endless = await until(`document.querySelector('.list-more[data-endless] [data-ui="list-more"]') && ((f) => !f || getComputedStyle(f).display === 'none')(document.querySelector('.shell > .site-footer'))`, 4000);
        await js(`document.querySelector('.list-more').scrollIntoView({ block: 'end' })`);
        const grown = await until(`document.querySelectorAll('.discussion-rows .discussion-row').length > ${firstRows}`, 8000);
        const told = await until(`(document.querySelector('[data-ui="list-status"]')?.textContent ?? '').trim().length > 0`, 4000);
        const ids = await js(`[...document.querySelectorAll('.discussion-rows .discussion-row')].map((r) => r.dataset.id)`);
        check(S, 'the main column\'s discussions list reads its next page as its end is scrolled to, once, says how many came, and keeps the footer aside while there is more', firstRows === 20 && endless && grown && told && new Set(ids).size === ids.length, { firstRows, endless, grown, told, rows: ids.length });
        // Scrolled, the header went compact: the checks after start from the page as it opens.
        await ready('/discussions', '[data-ui="list-display-trigger"]');
        const choice = (name, value) => `.list-views-facet[data-name="${name}"] [data-ui="list-views-choice"][data-value="${value}"]`;
        await js(`window.__tabsNav = document.querySelector('[data-ui="page-header-tabs"]')`);
        const clearEdge = 'rgba(0, 0, 0, 0)';
        const displayButton = () => js(`(() => {
            const b = document.querySelector('[data-ui="list-display-trigger"]');
            const look = getComputedStyle(b);
            const r = b.getBoundingClientRect();
            return {
                name: b.getAttribute('aria-label'),
                count: b.querySelector('[data-ui="list-display-count"]')?.textContent ?? null,
                fill: look.backgroundColor,
                ink: look.color,
                edge: look.borderTopColor,
                tabs: ['.u-tab:not([aria-current])', '.u-tab[aria-current="page"]'].map((s) => getComputedStyle(document.querySelector('[data-ui="page-header-tabs"] ' + s))).map((t) => [t.backgroundColor, t.color]),
                box: [r.x, r.y, r.width, r.height].map(Math.round),
                facets: [...document.querySelectorAll('[data-ui="list-display"] .list-views-facet')].map((f) => f.dataset.name),
            };
        })()`);
        const atRest = await displayButton();
        await clickOn('[data-ui="list-display-trigger"]');
        await until(`document.querySelector('${choice('sort', 'recent')}')`, 8000);
        await sleep(300);
        const opened = await displayButton();
        await clickOn(choice('sort', 'recent'));
        const reordered = await until(`location.search === '?sort=recent' && document.querySelector('${choice('sort', 'recent')}')?.getAttribute('aria-pressed') === 'true' && document.querySelector('[data-ui="list-display"] [data-ui="list-views-reset"]') && !document.querySelector('[data-ui="list-views-changes"]')`, 8000);
        await sleep(450);
        const sorted = await records();
        const kept = await js(`document.querySelector('[data-ui="page-header-tabs"]') === window.__tabsNav`);
        const on = await displayButton();
        check(S, 'Display puts the order in the address, marks it and offers Reset at the menu\'s foot, nothing under the tabs, the list redrawn in place: no transition, the tabs the same element', reordered && sorted.length === 0 && kept, { reordered, kept, vts: sorted.map((v) => v.vt) });
        check(
            S,
            'the one menu holds the order and the filters; its button is filled as a resting tab with no edge, open or with an option changed it has the chosen tab\'s look, and it counts the change on its corner and in its name, and stays where it was, as large',
            atRest.count === null && atRest.name === 'Display' && [atRest, opened, on].every((b) => b.edge === clearEdge) && atRest.fill !== clearEdge && [atRest.fill, atRest.ink].join() === atRest.tabs[0].join() && opened.count === null && on.count === '1' && on.name === 'Display, 1 option changed' &&
                [opened, on].every((b) => b.fill !== atRest.fill && [b.fill, b.ink].join() === b.tabs[1].join()) &&
                on.box.join() === atRest.box.join() && on.facets.join() === 'sort,category,filter,period',
            { atRest, opened, on },
        );
        // Where the menu is taller than its room (a phone, many categories) it scrolls, and its foot stays in sight.
        const foot = await js(`(() => {
            const p = document.querySelector('[data-ui="list-display"]');
            p.style.setProperty('max-block-size', '240px');
            const f = p.querySelector('[data-ui="list-views-foot"]').getBoundingClientRect();
            const box = p.getBoundingClientRect();
            const out = { scrolls: p.scrollHeight > p.clientHeight, top: p.scrollTop, within: f.top > box.top && f.bottom <= box.bottom + 1 };
            p.style.removeProperty('max-block-size');
            return out;
        })()`);
        check(S, "a Display menu taller than its room scrolls with Reset and Save view in sight at its foot", foot.scrolls && foot.top === 0 && foot.within, foot);
        // Two options that no tab has: the count adds up, in the button's name too. The list's answer is kept back until a
        // choice further down has focus.
        const answer = await hold('GET', '*/layout/resolve*period%3Dyear*', 8000, { every: true });
        await clickOn(choice('period', 'year'));
        await until(`location.search.includes('period=year') && document.querySelector('[data-ui="list-display-count"]')?.textContent === '2'`, 8000);
        const two = await displayButton();
        // The foot never lies over a choice being used: one that takes focus scrolls clear of it, and so does the one
        // pressed as the foot comes in.
        const clearOf = (chip) => js(`(() => {
            const f = document.querySelector('[data-ui="list-views-foot"]').getBoundingClientRect();
            const c = ${chip}.getBoundingClientRect();
            const box = document.querySelector('[data-ui="list-display"]').getBoundingClientRect();
            return { clear: c.bottom <= f.top + 1 && c.top >= box.top - 1, chip: [Math.round(c.top), Math.round(c.bottom)], foot: Math.round(f.top) };
        })()`);
        const last = `[...document.querySelectorAll('[data-ui="list-display"] [data-ui="list-views-choice"]')].at(-1)`;
        await js(`(() => { const p = document.querySelector('[data-ui="list-display"]'); p.style.setProperty('max-block-size', '240px'); const c = ${last}; p.querySelector('[data-ui="list-views-choice"]').focus(); p.scrollTop = 0; p.scrollTop = c.getBoundingClientRect().bottom - p.getBoundingClientRect().bottom + 10; c.focus(); })()`);
        await sleep(100);
        const askedFor = await answer.paused;
        await answer.release();
        await until(`performance.getEntriesByType('resource').some((r) => /layout\\/resolve.*period%3Dyear/.test(r.name) && r.responseEnd > 0)`, 8000);
        await sleep(300);
        const focusClear = await clearOf(last);
        check(S, "the list's answer coming while Display is open leaves its choices as they are, focus on the one that has it", askedFor && (await js(`document.activeElement === ${last}`)), { askedFor, focus: await js(`document.activeElement?.dataset.ui ?? document.activeElement?.tagName`) });
        await js(`document.querySelector('[data-ui="list-display"]').style.removeProperty('max-block-size')`);
        await clickOn(choice('period', ''));
        await clickOn(choice('sort', 'activity'));
        await until(`location.search === '' && !document.querySelector('[data-ui="list-views-foot"]')`, 8000);
        await js(`(() => { const p = document.querySelector('[data-ui="list-display"]'); p.style.setProperty('max-block-size', '240px'); p.scrollTop = p.scrollHeight; ${last}.click(); })()`);
        await until(`document.querySelector('[data-ui="list-views-foot"]')`, 8000);
        await sleep(200);
        const pressClear = await clearOf(last);
        await js(`document.querySelector('[data-ui="list-display"]').style.removeProperty('max-block-size')`);
        await clickOn(choice('period', ''));
        await until(`location.search === ''`, 8000);
        check(S, "Display counts two options, and its foot covers neither a choice that takes focus nor the one just pressed", two.count === '2' && two.name === 'Display, 2 options changed' && focusClear.clear && pressClear.clear, { two, focusClear, pressClear });
        // A change that makes the list another tab's view is that tab, at its path, still in place.
        await clickOn(choice('sort', 'top'));
        await until(`location.search === '?sort=top'`, 8000);
        // The same menu, still open, has the filters: Top with a month is Popular's own, so there is nothing to count.
        await js(`window.__vts.length = 0`);
        await clickOn(choice('period', 'month'));
        const onPopular = await until(`location.pathname === '/discussions/popular' && location.search === '' && document.querySelector('[data-ui="page-tab"][aria-current="page"]')?.getAttribute('href') === '/discussions/popular' && !document.querySelector('[data-ui="list-views-foot"]') && !document.querySelector('[data-ui="list-display-count"]')`, 8000);
        await sleep(450);
        const moved = await records();
        check(S, 'Top and Past month on All is Popular, at its path and its tab, with no change shown or counted and no transition', onPopular && moved.length === 0, { onPopular, vts: moved.map((v) => v.vt) });
        await key('Escape');

        // The section's header: its tabs crossfade, no sliding mark (/ui/tabs's lab). Scrolled down by the reader it stays
        // at the top, compact: every part a step down the token scale (mini buttons, `sm` tabs, --text-l), its title's line
        // and its icon's box the buttons' height at both sizes with the glyph 8 px inside (36 · 28 full, 28 · 20 compact),
        // its background and line across the content column, the list under it not moved, and every size changing
        // with a transition. A tab keeps it compact, though the next page opens at the top, and keeps it where it was: at
        // the top, not the page's padding lower, with the list right under it from its first frame, as far as under a full
        // one and no further. Back puts the last page back where it was left, with the room it had. The reader pushing up
        // at the top makes the header full again, and the next tab keeps that (member/head-stick.ts).
        // A Mac draws its scroll bars over the page or beside it as a mouse comes and goes, and changes that while the
        // browser runs: the title, sized by the window's width, is then 0.09 px another size.
        const titleAs = (a, b) => Math.abs(a.title - b.title) < 0.1;
        const headAt = async () => js(`(() => {
            const h = document.querySelector('[data-ui="page-header"]');
            const tok = (n) => parseFloat(getComputedStyle(document.documentElement).getPropertyValue(n));
            const tall = (el) => Math.round(el.getBoundingClientRect().height);
            const box = h.getBoundingClientRect();
            const column = h.closest('main').getBoundingClientRect();
            const bg = getComputedStyle(h, '::before');
            const buttons = [...h.querySelectorAll('.page-head-actions .button, .list-views-menu')];
            return {
                compact: h.hasAttribute('data-compact'),
                path: location.pathname,
                scrollY: Math.round(scrollY),
                top: Math.round(box.top),
                y: Math.round(document.querySelector('.layout-main').getBoundingClientRect().top + scrollY),
                gap: Math.round(document.querySelector('.layout-main').getBoundingClientRect().top - box.bottom),
                size: h.querySelector('.u-tabs').dataset.size,
                variant: h.querySelector('.u-tabs').dataset.variant,
                tab: tall(h.querySelector('.u-tab')),
                buttons: buttons.map(tall),
                mini: buttons.every((b) => b.classList.contains('mini')),
                title: parseFloat(getComputedStyle(h.querySelector('.page-head-title')).fontSize),
                icon: tall(h.querySelector('.page-head-icon')),
                glyph: tall(h.querySelector('.page-head-icon svg')),
                lineHeight: parseFloat(getComputedStyle(h.querySelector('.page-head-title')).lineHeight),
                tokens: { xs: tok('--control-xs'), sm: tok('--control-sm'), l: tok('--text-l') },
                line: bg.boxShadow.includes('inset') && bg.opacity === '1',
                from: Math.round(box.left + parseFloat(bg.insetInlineStart) - column.left),
                to: Math.round(column.right - (box.right - parseFloat(bg.insetInlineEnd))),
                moves: {
                    button: getComputedStyle(buttons[0]).transitionProperty,
                    tab: getComputedStyle(h.querySelector('.u-tab')).transitionProperty,
                    title: getComputedStyle(h.querySelector('.page-head-title')).transitionProperty,
                },
                mark: !!h.querySelector('.nav-indicator'),
            };
        })()`);
        const wheel = async (deltaY) => {
            const at = await js(`(() => { const r = document.querySelector('.layout-main').getBoundingClientRect(); return [Math.round(r.left + r.width / 2), Math.round(Math.min(innerHeight - 40, r.top + 200))]; })()`);
            await send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: at[0], y: Math.max(at[1], 200), deltaX: 0, deltaY });
            await sleep(700);
        };
        await js(`(() => { const pad = document.createElement('div'); pad.id = 'e2e-head-pad'; pad.style.setProperty('block-size', '3000px'); document.querySelector('.layout-main').append(pad); window.scrollTo(0, 0); })()`);
        await sleep(400);
        const rest = await headAt();
        await wheel(600);
        const down = await headAt();
        check(
            S,
            "the section's tabs crossfade with no sliding mark; its title's line and icon box are its buttons' height; scrolled down, its header stays at the top, compact in the tokens' sizes, across the column with a line under it, the list not moved",
            !rest.mark && /background/.test(rest.moves.tab) && !rest.compact && rest.size !== 'sm' && down.compact && down.scrollY > 0 && down.top === 0 && down.y === rest.y &&
                rest.variant === 'capsule' && down.variant === 'capsule' && down.size === 'sm' && down.tab === down.tokens.xs && down.mini && down.buttons.every((b) => b === down.tokens.xs) &&
                down.title === down.tokens.l && down.title < rest.title && down.line && down.from === 0 && down.to === 0 &&
                rest.buttons.every((b) => b === rest.tokens.sm) && rest.icon === rest.tokens.sm && rest.glyph === rest.tokens.sm - 8 && rest.lineHeight === rest.tokens.sm &&
                down.icon === down.tokens.xs && down.glyph === down.tokens.xs - 8 && down.lineHeight === down.tokens.xs,
            { rest, down },
        );
        check(
            S,
            "every size the header's parts change between full and compact moves with a transition",
            ['block-size', 'inline-size', 'padding', 'font-size'].every((p) => down.moves.button.includes(p)) && ['block-size', 'padding', 'font-size'].every((p) => down.moves.tab.includes(p)) && ['font-size', 'line-height'].every((p) => down.moves.title.includes(p)),
            down.moves,
        );
        // The list's distance under the header in every frame the page is at its top, read once the frame is drawn.
        await js(`(() => {
            const gaps = (window.__gaps = new Set());
            const { port1, port2 } = new MessageChannel();
            port1.onmessage = () => scrollY === 0 && gaps.add(Math.round(document.querySelector('.layout-main').getBoundingClientRect().top - document.querySelector('[data-ui="page-header"]').getBoundingClientRect().bottom));
            const each = () => window.__gaps === gaps && (port2.postMessage(0), requestAnimationFrame(each));
            each();
            // Where the page is as the tab is pressed: clickOn scrolls before it presses.
            document.addEventListener('pointerdown', () => (window.__left = Math.round(scrollY)), { capture: true, once: true });
        })()`);
        const onTab = (path) => until(`location.pathname === '${path}' && document.querySelector('[data-ui="page-tab"][aria-current="page"]')?.getAttribute('href') === '${path}'`, 8000);
        await clickOn('[data-ui="page-tab"][href="/discussions"]');
        await onTab('/discussions');
        await sleep(700);
        const gaps = await js(`(() => { const seen = [...window.__gaps]; window.__gaps = null; return seen; })()`);
        const switched = await headAt();
        const pressedAt = await js(`window.__left`);
        await js(`history.back()`);
        await onTab('/discussions/popular');
        await sleep(700);
        const returned = await headAt();
        await js(`history.forward()`);
        await onTab('/discussions');
        await sleep(700);
        const forwarded = await headAt();
        await wheel(-300);
        const pushed = await headAt();
        // Back from there, where the header is full: the list is where it was left in every frame it is drawn in, not only
        // once the header has settled. Its place in the window, from the frame the tab's page is drawn in.
        await js(`(() => {
            const seen = (window.__places = []);
            const { port1, port2 } = new MessageChannel();
            port1.onmessage = () => {
                if (document.querySelector('[data-ui="page-tab"][aria-current="page"]')?.getAttribute('href') !== '/discussions/popular') return;
                const at = Math.round(document.querySelector('.layout-main').getBoundingClientRect().top);
                if (seen.at(-1) !== at) seen.push(at);
            };
            const each = () => window.__places === seen && (port2.postMessage(0), requestAnimationFrame(each));
            each();
        })()`);
        await js(`history.back()`);
        await onTab('/discussions/popular');
        await sleep(700);
        const heldAt = await js(`(() => { const seen = window.__places; window.__places = null; return seen; })()`);
        const fromFull = await headAt();
        check(
            S,
            'Back from a tab whose header is full puts the compact header and the list back at once, where they were in every frame',
            !pushed.compact && fromFull.compact && fromFull.scrollY === pressedAt && fromFull.y === down.y && heldAt.length === 1 && heldAt[0] === down.y - pressedAt,
            { heldAt, left: [pressedAt, down.y], fromFull: [fromFull.scrollY, fromFull.y, fromFull.compact] },
        );
        await js(`history.forward()`);
        await onTab('/discussions');
        await sleep(700);
        await wheel(-300);
        await clickOn('[data-ui="page-tab"][href="/discussions/popular"]');
        await until(`location.pathname === '/discussions/popular'`, 8000);
        await sleep(700);
        const afterNext = await headAt();
        // The page moved with no `scroll` said yet as a tab is pressed, as when the header has just changed its size:
        // Back is to where it was then.
        await js(`window.scrollTo(0, 500)`);
        await sleep(700);
        await js(`(window.scrollTo(0, 507), document.querySelector('[data-ui="page-tab"][href="/discussions"]').click())`);
        await onTab('/discussions');
        await sleep(700);
        await js(`history.back()`);
        await onTab('/discussions/popular');
        await sleep(700);
        const unsaid = await js(`Math.round(scrollY)`);
        check(S, 'Back puts the page where it was as the tab was pressed, not where its last scroll event said', unsaid === 507, { pressed: 507, said: 500, back: unsaid });
        // At its top with the header full, as the checks after this one take it.
        await js(`window.scrollTo(0, 0)`);
        await sleep(300);
        await wheel(-300);
        await js(`document.getElementById('e2e-head-pad')?.remove()`);
        check(
            S,
            "a tab keeps the header compact, at the top though its page opens at the top, the list right under it from the first frame; pushing up there makes it full again, and the next tab keeps it full",
            switched.compact && switched.scrollY === 0 && switched.top === 0 && switched.gap === rest.gap && gaps.length === 1 && gaps[0] === rest.gap && switched.size === 'sm' && !pushed.compact && pushed.top === rest.top && pushed.y === rest.y && pushed.size === rest.size && titleAs(pushed, rest) && !afterNext.compact && titleAs(afterNext, rest),
            { gaps, rest: rest.gap, switched, pushed, afterNext },
        );
        check(
            S,
            'Back from the tab puts the list where it was left under the compact header, and Forward puts the tab right under it again',
            pressedAt > 0 && returned.compact && returned.scrollY === pressedAt && returned.y === down.y && forwarded.compact && forwarded.scrollY === 0 && forwarded.gap === rest.gap,
            { left: [pressedAt, down.y], returned: [returned.scrollY, returned.y, returned.compact], forwarded: [forwarded.scrollY, forwarded.gap, forwarded.compact] },
        );

        // A tab whose page this tab doesn't hold yet: until it comes the last tab's list stays, and nothing of it shows as
        // a change of the new tab's: nothing is drawn under the tabs (lists/views.tsx). Its page is asked for slowly
        // here, so that moment is long enough to see.
        const ghosts = await js(`(async () => {
            const sleep = (t) => new Promise((r) => setTimeout(r, t));
            const fetchWas = window.fetch;
            window.fetch = async (...a) => {
                if (String(a[0]?.url ?? a[0]).includes('/layout/resolve')) await sleep(900);
                return fetchWas(...a);
            };
            const seen = [];
            const watch = new MutationObserver(() => {
                const chips = [...document.querySelectorAll('[data-ui="list-views-changes"], [data-ui="list-views-change"]')].map((c) => c.textContent);
                if (chips.length) seen.push({ at: location.pathname + location.search, chips });
            });
            watch.observe(document.body, { subtree: true, childList: true, characterData: true });
            const visited = [];
            for (const href of ['/discussions/unanswered', '/discussions/popular']) {
                document.querySelector('[data-ui="page-tab"][href="' + href + '"]').click();
                await sleep(1600);
                visited.push(location.pathname);
            }
            watch.disconnect();
            window.fetch = fetchWas;
            return { seen, visited };
        })()`);
        check(
            S,
            "a tab not visited yet shows none of the last tab's list as a change while its own comes",
            ghosts && ghosts.seen.length === 0 && ghosts.visited.join() === '/discussions/unanswered,/discussions/popular',
            ghosts,
        );

        // A category chosen from the menu is a filter of the list, shown in Display alone: nothing under the tabs, the
        // header as tall as before, one more on the button's count; in the menu it is chosen, with Reset and Save view at its foot.
        // The "+" after the tabs saves a view too, and gives focus back when its dialog closes.
        await clickOn('.categories-nav .categories-item:first-of-type');
        await until(`!new URLSearchParams(location.search).has('category')`, 8000);
        await sleep(400);
        const headTall = () => js(`Math.round(document.querySelector('[data-ui="page-header"]').getBoundingClientRect().height)`);
        const tallBefore = await headTall();
        // The list is titled by the category it shows, in the same place whichever that is, and the page is named by both.
        const listTitled = () => js(`(() => {
            const block = document.querySelector('.block-discussion_list');
            const lit = document.querySelector('.categories-nav [aria-current="page"] .u-menu-row-label');
            return { title: block.querySelector('.block-title')?.textContent, lit: lit?.textContent, rows: Math.round(block.querySelector('.discussion-rows').getBoundingClientRect().top), page: document.title.replace(/^\\(\\d+\\+?\\) /, '') };
        })()`);
        const titledAll = await listTitled();
        const picked = await js(`(() => { const a = document.querySelectorAll('.categories-nav a.categories-item')[1]; a.click(); return new URL(a.href).searchParams.get('category'); })()`);
        const filteredBy = await until(`new URLSearchParams(location.search).get('category') === '${picked}'`, 8000);
        await sleep(500);
        const quiet = await js(`({ row: !!document.querySelector('[data-ui="list-views-changes"]'), count: document.querySelector('[data-ui="list-display-count"]')?.textContent ?? null })`);
        const tallAfter = await headTall();
        const titledOne = await listTitled();
        check(
            S,
            "the list is titled by the category chosen, or All discussions, in the same place, and the browser's tab names it",
            titledAll.title === 'All discussions' && titledAll.lit === titledAll.title && !!titledAll.page &&
                !!titledOne.lit && titledOne.lit !== titledAll.lit && titledOne.title === titledOne.lit && titledOne.page === `${titledOne.lit} · ${titledAll.page}` &&
                titledOne.rows === titledAll.rows,
            { titledAll, titledOne },
        );
        await clickOn('[data-ui="list-display-trigger"]');
        const inFilter = await until(`document.querySelector('${choice('category', picked)}')?.getAttribute('aria-pressed') === 'true' && document.querySelector('[data-ui="list-display"] [data-ui="list-views-reset"]') && document.querySelector('[data-ui="list-display"] [data-ui="list-views-save"]')`, 8000);
        await key('Escape');
        await until(`!document.querySelector('[data-ui="list-display"] [data-ui="list-views-reset"]')`, 4000);
        await clickOn('[data-ui="list-views-add"]');
        const addOpens = await until(`document.activeElement?.dataset.ui === 'list-views-name'`, 8000);
        await key('Escape');
        const addBack = await until(`document.activeElement?.dataset.ui === 'list-views-add'`, 4000);
        check(
            S,
            'a category chosen from the menu filters the list with nothing under the tabs, the header as tall, counted on Display; the menu shows it chosen with Reset and Save view, and the "+" tab opens the save dialog and takes focus back',
            !!filteredBy && !quiet.row && quiet.count === '1' && tallAfter === tallBefore && !!inFilter && !!addOpens && !!addBack,
            { picked, quiet, tallBefore, tallAfter, inFilter, addOpens, addBack },
        );

        {
            // The header's Search narrows the list in place (lists/search.tsx): the category, the count on Display and the
            // header's height stay, typing goes on where it was while rows come, one letter asks for nothing, the section's
            // tabs keep the words, and Escape gives the list and the button back.
            const field = `document.querySelector('[data-ui="list-search-field"]')`;
            const searchedList = () => js(`(() => {
                const input = ${field};
                const q = new URLSearchParams(location.search);
                return {
                    q: q.get('q'), category: q.get('category'), value: input?.value ?? null, caret: input?.selectionStart ?? null, focused: !!input && document.activeElement === input,
                    titles: [...document.querySelectorAll('.block-discussion_list .discussion-rows > *')].map((r) => r.textContent),
                    count: document.querySelector('[data-ui="list-display-count"]')?.textContent ?? null,
                    tab: document.querySelector('[data-ui="page-tab"][href^="/discussions/popular"]')?.getAttribute('href'),
                    said: document.querySelector('[data-ui="list-search-status"]')?.textContent ?? null,
                    button: !!document.querySelector('[data-ui="page-header-search"]'),
                };
            })()`);
            // Three in the category, the first alone with its word, typed in three parts.
            const word = 'lighthouse';
            /** Has the page's next answers come `ms` later, each changed by `change` (its source), until the tab loads again. */
            const answers = (change, ms) => js(`(() => {
                const was = window.fetch;
                window.fetch = async (...a) => {
                    const answer = await was(...a);
                    if (!String(a[0]?.url ?? a[0]).includes('/layout/resolve')) return answer;
                    await new Promise((r) => setTimeout(r, ${ms}));
                    return new Response(JSON.stringify((${change})(await answer.json())), { headers: { 'content-type': 'application/json' } });
                };
            })()`);
            const slowly = (ms) => answers('(page) => page', ms);
            const found = [];
            for (const title of ['A lighthouse to search for', 'Another in the category', 'One more in the category'])
                found.push(await api('POST', '/discussions', { title, body_html: '<p>Its body.</p>', category_id: picked }, me.token));
            await ready(`/discussions?category=${picked}`, `.discussion-row[data-id="${found[2].id}"]`);
            const wholeList = await searchedList();
            // Each category says how many the list shows with it chosen, an empty one nothing, in a row as tall; the words
            // the list is searched for change none of it, nor the links themselves.
            const saysHow = () => js(`[...document.querySelectorAll('.categories-nav a.categories-item')].map((a) => {
                const r = a.getBoundingClientRect(), n = a.querySelector('.u-count'), c = n?.getBoundingClientRect();
                return { id: new URL(a.href).searchParams.get('category'), says: n?.textContent ?? '', tall: Math.round(r.height), inside: !c || (c.right <= r.right && c.top >= r.top && c.bottom <= r.bottom) };
            })`);
            const says = await saysHow();
            const holds = await Promise.all(says.slice(1).map(async ({ id }) => (await api('GET', `/discussions?category=${id}&limit=100`, undefined, me.token)).items.length));
            await js(`(window.__links = [...document.querySelectorAll('.categories-nav a.categories-item')], 1)`);
            await js(`(window.__vts.length = 0, window.__field = null)`);
            await clickOn('[data-ui="page-header-search"]');
            await until(`document.activeElement === ${field}`, 4000);
            await js(`window.__field = ${field}`);
            await send('Input.insertText', { text: word[0] });
            await sleep(500);
            const oneLetter = await searchedList();
            await send('Input.insertText', { text: word.slice(1, 3) });
            await until(`new URLSearchParams(location.search).get('q') === '${word.slice(0, 3)}'`, 8000);
            await sleep(500);
            const part = await searchedList();
            await send('Input.insertText', { text: word.slice(3) });
            await until(`new URLSearchParams(location.search).get('q') === '${word}' && ${ui('list-search-status')}?.textContent`, 8000);
            const whole = await searchedList();
            const searchTall = await headTall();
            const saysSearched = await saysHow();
            const sameLinks = await js(`[...document.querySelectorAll('.categories-nav a.categories-item')].every((a, i) => a === window.__links[i])`);
            check(
                S,
                'each category says how many discussions the list shows with it chosen, an empty one nothing, and a search changes neither the counts nor the links',
                says[0].says === '' && holds.some((n) => n >= 3) && holds.includes(0) && says.slice(1).every((c, i) => c.says === (holds[i] > 99 ? '99+' : holds[i] ? String(holds[i]) : '')) &&
                    says.every((c) => c.inside && c.tall === says[0].tall) && JSON.stringify(saysSearched) === JSON.stringify(says) && sameLinks,
                { says, holds, saysSearched, sameLinks },
            );
            const sameField = await js(`window.__field === ${field}`);
            await send('Input.insertText', { text: 'zzqx' });
            const nothingMatches = await until(`document.querySelector('[data-ui="list-empty"][data-searched] [data-ui="list-empty-clear"]')`, 8000);
            const inPlaceVts = await records();
            await key('Escape');
            await until(`!new URLSearchParams(location.search).has('q') && !${field}`, 8000);
            await sleep(500);
            const after = await searchedList();
            const buttonFocused = await js(`document.activeElement?.dataset.ui === 'page-header-search'`);
            check(
                S,
                "the header's Search narrows the list in place: the category, Display's count and the header's height stay, typing isn't interrupted, one letter asks for nothing, the tabs keep the words and Escape clears them",
                oneLetter.q === null && oneLetter.focused && part.q === word.slice(0, 3) && part.focused && part.caret === 3 &&
                    whole.value === word && whole.focused && whole.category === picked && whole.count === '1' && whole.titles.length === 1 && whole.titles[0].includes('A lighthouse to search for') && wholeList.titles.length >= 3 && !!whole.said &&
                    whole.tab === `/discussions/popular?q=${word}` && searchTall === tallBefore && sameField && !!nothingMatches && inPlaceVts.length === 0 &&
                    after.q === null && after.category === picked && after.titles.length === wholeList.titles.length && after.button && buttonFocused,
                { word, oneLetter, part, whole, searchTall, tallBefore, sameField, nothingMatches, vts: inPlaceVts.map((v) => v.vt), after, buttonFocused },
            );
            // Shared, the address opens the list searched, with the field showing the words; a page whose list isn't searched keeps the link.
            await ready(`/discussions?category=${picked}&q=${word}`, '[data-ui="list-search-field"]');
            const shared = await searchedList();
            // Such a field stays while its words are changed, though the address has none for a moment.
            const erase = async () => {
                await js(`${field}.select()`);
                await key('Backspace');
            };
            await js(`${field}.focus()`);
            await erase();
            await until(`!new URLSearchParams(location.search).has('q')`, 8000);
            await sleep(400);
            const emptied = await searchedList();
            await send('Input.insertText', { text: word.slice(0, 4) });
            const typedAgain = await until(`new URLSearchParams(location.search).get('q') === '${word.slice(0, 4)}'`, 8000);
            // Words typed as the page is left go nowhere: the next page's address has none.
            await erase();
            await send('Input.insertText', { text: 'kept' });
            // Its answer comes after the typing rested, so the list left is still shown when it does.
            await slowly(700);
            await js(`document.querySelector('.rail a[href="/posts"]').click()`);
            await until(`location.pathname === '/posts'`, 4000);
            await sleep(1500);
            const leftFor = await js(`location.pathname + location.search`);
            check(S, 'a field an address opened stays while its words are erased and typed again, and words typed as the page is left are not put in the next address', emptied.focused && emptied.value === '' && emptied.q === null && typedAgain && leftFor === '/posts', { emptied, typedAgain, leftFor });
            // Back from an item, the list is as it was searched.
            await ready(`/discussions?q=${word}`, '.discussion-row');
            await js(`document.querySelector('.discussion-row a[href^="/discussions/"]').click()`);
            await until(`/^\\/discussions\\/\\d+$/.test(location.pathname) && !document.querySelector('.discussion-row')`, 8000);
            const onItem = await js(`location.pathname + location.search`);
            await js(`history.back()`);
            await until(`location.pathname === '/discussions' && document.querySelector('.discussion-row')`, 8000);
            await sleep(400);
            const back = await searchedList();
            check(S, 'Back from an item found by a search shows the list searched, its words in the field', onItem === `/discussions/${found[0].id}` && back.q === word && back.value === word && back.titles.length === 1, { onItem, back });
            // The field is its button's height, at rest, scrolled and compact, in the button's place.
            const sizes = () => js(`(() => {
                const tall = (el) => Math.round(el.getBoundingClientRect().height);
                const tok = (n) => parseFloat(getComputedStyle(document.documentElement).getPropertyValue(n));
                return { field: tall(${field}), action: tall(document.querySelector('[data-ui="page-header-action"]')), sm: tok('--control-sm'), xs: tok('--control-xs'), head: tall(document.querySelector('[data-ui="page-header"] .page-head-row')) };
            })()`);
            await ready('/discussions', '.discussion-row');
            const without = await js(`Math.round(document.querySelector('[data-ui="page-header"] .page-head-row').getBoundingClientRect().height)`);
            await clickOn('[data-ui="page-header-search"]');
            await until(`document.activeElement === ${field}`, 4000);
            await sleep(400);
            const resting = await sizes();
            await js(`(document.documentElement.dataset.density = 'compact', 1)`);
            await sleep(500);
            // Compact is for a mouse alone: without a fine pointer (a CI machine's browser) the sizes stay.
            const dense = { ...(await sizes()), fine: await js(`matchMedia('(pointer: fine)').matches`) };
            await js(`(delete document.documentElement.dataset.density, 1)`);
            await wheel(500);
            await sleep(500);
            const scrolled = { ...(await sizes()), compact: await js(`document.querySelector('[data-ui="page-header"]').hasAttribute('data-compact')`), focused: await js(`document.activeElement === ${field}`) };
            check(
                S,
                "the search field is as tall as the header's buttons, at rest, in compact density and scrolled, and opening it leaves the header as tall",
                resting.field === resting.sm && resting.action === resting.sm && resting.head === without && dense.field === dense.sm && dense.action === dense.sm && (dense.fine ? dense.sm < resting.sm : dense.sm === resting.sm) && scrolled.compact && scrolled.field === scrolled.xs && scrolled.action === scrolled.xs && scrolled.focused,
                { without, resting, dense, scrolled },
            );
            // A section whose submenu is off, but for a link to another site: the page stays while its list is searched,
            // however long the answer takes, and the words aren't given to that site.
            await ready('/about', '.rail a[href="/files"]');
            await answers(`(page) => { if (page.uri === '/files' && page.header) page.header.tabs = [{ ...page.header.tabs[0], id: 'away', target: { type: 'url', href: 'https://help.example.com/guide' } }]; return page; }`, 600);
            await js(`document.querySelector('.rail a[href="/files"]').click()`);
            await until(`location.pathname === '/files' && document.querySelector('[data-ui="page-header-search"]') && document.querySelector('[href^="https://help.example.com"]')`, 8000);
            await clickOn('[data-ui="page-header-search"]');
            await until(`document.activeElement === ${field}`, 4000);
            await js(`window.__field = ${field}`);
            await send('Input.insertText', { text: 'zzqx' });
            await until(`location.search === '?q=zzqx'`, 4000);
            await sleep(1300);
            const alone1 = await js(`({ same: window.__field === ${field}, focused: document.activeElement === ${field}, found: !!document.querySelector('[data-ui="list-empty"][data-searched]'), away: document.querySelector('[href^="https://help.example.com"]')?.getAttribute('href') })`);
            check(S, "a section with no tabs of its own stays while its list is searched, and a tab to another site isn't given the words", alone1.same && alone1.focused && alone1.found && alone1.away === 'https://help.example.com/guide', alone1);
            check(S, 'a shared address opens the list searched, its words in the field', shared.value === word && !shared.focused && shared.titles.length === whole.titles.length, shared);
            for (const { id } of found) await api('DELETE', `/discussions/${id}`, undefined, me.token);
            await ready(`/discussions?category=${picked}`, '.categories-nav .categories-item');
        }
        await clickOn('.categories-nav .categories-item:first-of-type');
        await until(`!new URLSearchParams(location.search).has('category')`, 8000);
        if ((await js('location.pathname')) !== '/discussions/popular') {
            await clickOn('[data-ui="page-tab"][href="/discussions/popular"]');
            await until(`location.pathname === '/discussions/popular' && location.search === ''`, 8000);
        }
        await sleep(400);

        // An icon is its control's size's, in both densities (/ui/sizing): 24 px in the sidebar's 44 px rows, 20 in the
        // header's 36 px buttons.
        const icons = await js(`(() => {
            const tok = (n) => parseFloat(getComputedStyle(document.documentElement).getPropertyValue(n));
            const tall = (el) => el && Math.round(el.getBoundingClientRect().height);
            return {
                tokens: { md: tok('--control-md'), sm: tok('--control-sm'), iconMd: tok('--icon-md'), iconSm: tok('--icon-sm') },
                rail: [tall(document.querySelector('.rail .nav-item.u-tab')), tall(document.querySelector('.rail .nav-item .nav-icon svg'))],
                button: [tall(document.querySelector('.page-head-actions .button:not(.icon)')), tall(document.querySelector('.page-head-actions .button:not(.icon) svg'))],
            };
        })()`);
        check(
            S,
            "a sidebar row's icon is a 44 px button's (24 px), a 36 px button's 20",
            icons.rail[0] === icons.tokens.md && icons.rail[1] === icons.tokens.iconMd && icons.button[0] === icons.tokens.sm && icons.button[1] === icons.tokens.iconSm,
            icons,
        );
        // A sidebar row's icon sits in a square of the row's height, the same space on every side, its 1 px border inside
        // that space (44 px: 24 and 10s; compact 40 px: 24 and 8s), and the Create button's icon where the rows' are.
        const insets = async (density) => js(`(async () => {
            const root = document.documentElement;
            const was = root.dataset.density;
            if (${JSON.stringify(density)} === 'compact') root.dataset.density = 'compact';
            else delete root.dataset.density;
            await new Promise((r) => setTimeout(r, 400));
            const tok = (n) => parseFloat(getComputedStyle(root).getPropertyValue(n));
            const room = (el) => {
                const r = el.getBoundingClientRect();
                const i = el.querySelector('svg').getBoundingClientRect();
                return [Math.round(r.height), Math.round(i.height), +(i.left - r.left).toFixed(1), +(i.top - r.top).toFixed(1), +(r.bottom - i.bottom).toFixed(1)];
            };
            const out = { md: tok('--control-md'), icon: tok('--icon-md'), row: room(document.querySelector('.rail .nav-item.u-tab')), create: room(document.querySelector('.rail .rail-create')) };
            if (was === undefined) delete root.dataset.density;
            else root.dataset.density = was;
            return out;
        })()`);
        const roomy = [await insets('standard'), await insets('compact')];
        const even = (m) => [m.row, m.create].every(([h, i, ...sides]) => h === m.md && i === m.icon && sides.every((x) => x === (m.md - m.icon) / 2));
        check(S, "a sidebar row's icon has the same space on every side, border included (10 px at 44, 8 at 40 compact), the Create button's too", roomy.every(even), roomy);
        // Every tab bar is capsules whose chosen fill crossfades in place: a profile's sections and search's kinds, as
        // the header's, have no sliding mark.
        const bar = (sel) => js(`(() => {
            const nav = document.querySelector('${sel}');
            const chosen = nav?.querySelector('[aria-current="page"]');
            return nav && chosen && { mark: !!nav.querySelector('.nav-indicator') || nav.hasAttribute('data-has-indicator'), fill: getComputedStyle(chosen).backgroundColor, moves: getComputedStyle(chosen).transition };
        })()`);
        await ready(`/people/${profile}`, `document.querySelector('[data-ui="profile-sections"] [aria-current="page"]')`);
        const profileBar = await bar('[data-ui="profile-sections"]');
        await ready('/search?q=an', `document.querySelector('[data-ui="search-kinds"] [aria-current="page"]')`);
        const searchBar = await bar('[data-ui="search-kinds"]');
        check(
            S,
            "a profile's sections and search's kinds crossfade their chosen fill in place, with no sliding mark",
            [profileBar, searchBar].every((b) => b && !b.mark && b.fill !== 'rgba(0, 0, 0, 0)' && /background 0\.2s/.test(b.moves)),
            { profileBar, searchBar },
        );
        await ready('/discussions/popular', `document.querySelector('[data-ui="page-tab"][aria-current="page"]')`);

        // Filters that leave the list empty say so, with how many of the view's own they hide and a way to reset them, in
        // a room of the list's height (lists/empty.tsx); Reset filters shows the view's own again. Help (seeded for the
        // categories check) has no discussions.
        await clickOn('[data-ui="page-tab"][href="/discussions"]');
        await until(`location.pathname === '/discussions' && location.search === '' && document.querySelectorAll('.categories-nav .categories-item').length >= 3`, 8000);
        // Until the tab's transition is over the pointer is over its picture of the page, and lights no row.
        await until(`!document.documentElement.matches(':active-view-transition')`, 5000);
        // The categories' rows and the list's are one design: under the pointer and held down they take the same fill, the
        // tokens', over the same block's, with nothing else drawn between; a press on a row's votes isn't the row's.
        const fills = async (row, at = '') => {
            const mouse = (type, x, y, more = {}) => send('Input.dispatchMouseEvent', { type, x, y, ...more });
            const read = async () => {
                await sleep(400);
                return js(`(() => {
                    const out = [];
                    for (let e = document.querySelector('${row}'); e && !e.matches('.block'); e = e.parentElement) out.push(getComputedStyle(e).backgroundColor);
                    // A menu's is its one highlight, under the row (app/glider.ts).
                    const host = document.querySelector('${row}').closest('[data-glider="on"]');
                    if (host && out[0] === 'rgba(0, 0, 0, 0)') out[0] = getComputedStyle(host, '::before').backgroundColor;
                    return { row: out[0], between: out.slice(1).every((c) => c === 'rgba(0, 0, 0, 0)'), block: getComputedStyle(document.querySelector('${row}').closest('.block')).backgroundColor };
                })()`);
            };
            await mouse('mouseMoved', 700, 2);
            const rest = await read();
            // Where the row is once the page is at rest, not while the list above it was still coming.
            const place = await js(`(() => { const r = document.querySelector('${row} ${at}').getBoundingClientRect(); return [r.x + 6, r.y + r.height / 2]; })()`);
            await mouse('mouseMoved', ...place);
            const hover = await read();
            await mouse('mousePressed', ...place, { button: 'left', buttons: 1, clickCount: 1 });
            const pressed = await read();
            // Let go elsewhere, so nothing opens.
            await mouse('mouseMoved', 700, 2, { button: 'left', buttons: 1 });
            await mouse('mouseReleased', 700, 2, { button: 'left', clickCount: 1 });
            return { rest, hover, pressed };
        };
        const token = (name) => js(`(() => { const p = document.createElement('p'); p.style.background = 'var(${name})'; document.body.append(p); const c = getComputedStyle(p).backgroundColor; p.remove(); return c; })()`);
        const rowFill = { hover: await token('--row-hover'), press: await token('--row-press') };
        const categoryFills = await fills('.categories-nav a:not([aria-current])');
        const listFills = await fills('.discussion-rows .discussion-row');
        const voteFills = await fills('.discussion-rows .discussion-row', '.discussion-row-aside .button');
        check(
            S,
            "a category's row and a discussion's have the same fills at rest, hovered and held down, over the same block with nothing between; holding a row's button doesn't press the row",
            JSON.stringify(categoryFills) === JSON.stringify(listFills) && listFills.rest.between && listFills.rest.row === 'rgba(0, 0, 0, 0)' && listFills.hover.row === rowFill.hover && listFills.pressed.row === rowFill.press &&
                rowFill.hover !== rowFill.press && voteFills.pressed.row === rowFill.hover,
            { rowFill, categoryFills, listFills, voteFills },
        );
        await clickOn('.categories-nav a[href$="category=9102"]');
        const emptied = await until(`new URLSearchParams(location.search).get('category') === '9102' && Number(document.querySelector('[data-ui="list-empty-hidden"]')?.dataset.count) > 0 && document.querySelector('[data-ui="list-empty"][data-filtered]')`, 8000);
        const empty = await js(`(() => {
            const e = document.querySelector('[data-ui="list-empty"]');
            return e && { text: e.innerText, height: Math.round(e.getBoundingClientRect().height), hidden: Number(document.querySelector('[data-ui="list-empty-hidden"]').dataset.count) };
        })()`);
        await clickOn('[data-ui="list-empty-reset"]');
        const reset = await until(`location.pathname === '/discussions' && location.search === '' && !document.querySelector('[data-ui="list-empty"]')`, 8000);
        check(
            S,
            'filters that leave a list empty say no discussions match them, how many they hide, and Reset filters shows the view again',
            !!emptied && empty && /No discussions matching the filters/.test(empty.text) && /hidden by filters/.test(empty.text) && empty.hidden > 0 && empty.height >= 320 && !!reset,
            { empty, reset },
        );
        await clickOn('[data-ui="page-tab"][href="/discussions/popular"]');
        await until(`location.pathname === '/discussions/popular' && location.search === ''`, 8000);
        await sleep(400);

        // A member's own view: saved from what the list shows, it is a tab of the section, current, with no transition;
        // it opens again from another tab, and its menu (Shift+F10 on the tab) deletes it, the list left as it was.
        await clickOn('[data-ui="list-display-trigger"]');
        await until(`document.querySelector('${choice('period', 'year')}')`, 8000);
        await clickOn(choice('period', 'year'));
        await until(`location.search === '?period=year' && document.querySelector('[data-ui="list-display"] [data-ui="list-views-save"]')`, 8000);
        await clickOn('[data-ui="list-display"] [data-ui="list-views-save"]');
        await until(`document.activeElement?.dataset.ui === 'list-views-name'`, 8000);
        await send('Input.insertText', { text: 'Top this year' });
        await js(`window.__vts.length = 0; performance.clearResourceTimings()`);
        await key('Enter');
        const mine = `[data-ui="page-tab"][data-saved-view]`;
        const saved = await until(`(() => { const t = document.querySelector('${mine}'); return t && t.textContent === 'Top this year' && t.getAttribute('aria-current') === 'page' && location.pathname === '/discussions/popular' && new URLSearchParams(location.search).get('period') === 'year' && new URLSearchParams(location.search).get('v') === t.dataset.savedView && !document.querySelector('[data-ui="list-views-foot"]') && !document.querySelector('[data-ui="page-tab"]:not([data-saved-view])[aria-current]') ? t.dataset.savedView : null; })()`, 8000);
        await sleep(450);
        const savedVts = await records();
        // Which saved view the list is (`?v=`) is the app's own to know: the page isn't asked for again for it.
        // (A discussion the pointer comes to rest on as the menu closes is read ahead, which is another page's: ahead.ts.)
        const reads = await js(`performance.getEntriesByType('resource').filter((r) => r.name.includes('/layout/resolve')).map((r) => new URL(r.name).searchParams.get('path'))`);
        const asked = reads.filter((p) => !/^\/discussions\/\d+$/.test(p ?? '')).length;
        check(S, 'Save view makes the list a tab of the section, current, at its own address, with no change shown, no transition and no page asked for', !!saved && savedVts.length === 0 && asked === 0, { saved, asked, reads, at: await js('location.pathname + location.search'), vts: savedVts.map((v) => v.vt) });
        // Opened cold, the view isn't known until the member's views are read (held back here): until then nothing is
        // counted, rather than all that sets it apart from the tab under it.
        const savedAt = await js('location.pathname + location.search');
        const early = await send('Page.addScriptToEvaluateOnNewDocument', {
            source: `if (self === top) {
                window.__counts = [];
                const was = window.fetch;
                window.fetch = async (...a) => {
                    if (String(a[0]?.url ?? a[0]).includes('/me/saved-views')) { window.__heldViews = true; await new Promise((r) => setTimeout(r, 900)); }
                    return was(...a);
                };
                new MutationObserver(() => {
                    const c = document.querySelector('[data-ui="list-display-count"]');
                    if (c) window.__counts.push(c.textContent);
                }).observe(document, { subtree: true, childList: true, characterData: true });
            }`,
        });
        await ready(savedAt, `${mine}[aria-current="page"]`);
        await sleep(200);
        const cold = await js(`({ held: !!window.__heldViews, counts: window.__counts, name: document.querySelector('[data-ui="list-display-trigger"]').getAttribute('aria-label') })`);
        await send('Page.removeScriptToEvaluateOnNewDocument', { identifier: (early.result ?? early).identifier });
        check(S, 'a saved view opened cold never counts its own options as changes while the views are read', cold.held && cold.counts.length === 0 && cold.name === 'Display', cold);
        // On Popular, the page it opens on: the address changes, the page doesn't.
        await ready('/discussions/popular', mine);
        // Its menu is the menus' code, loaded once the page is idle; until then the tab is a link alone.
        await until(`document.querySelector('${mine}[data-menu]')`, 8000);
        // Opened from the keyboard, the tab keeps focus: the row isn't drawn again when the address changes.
        await js(`document.querySelector('${mine}').focus()`);
        await key('Enter');
        const reopened = await until(`document.querySelector('${mine}')?.getAttribute('aria-current') === 'page' && new URLSearchParams(location.search).get('period') === 'year' && document.activeElement === document.querySelector('${mine}')`, 8000);
        // On touch, a long press on it opens its menu.
        await viewport(390, 844);
        await send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
        await sleep(300);
        const tabAt = await js(`(() => { const t = document.querySelector('${mine}'); t.scrollIntoView({ block: 'center', inline: 'center' }); const r = t.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
        await send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: tabAt[0], y: tabAt[1] }] });
        await sleep(750);
        await send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
        const pressed = await until(`document.querySelector('[data-ui="context-menu"] [role="menuitem"]') && new URLSearchParams(location.search).get('period') === 'year'`, 4000);
        await key('Escape');
        await send('Emulation.setTouchEmulationEnabled', { enabled: false });
        await viewport(1280, 800);
        check(S, 'on touch a long press on a saved tab opens its menu', pressed, tabAt);
        await until(`!document.querySelector('[data-ui="context-menu"] [role="menuitem"]')`, 4000);
        await js(`document.querySelector('${mine}').focus()`);
        await key('F10', { shift: true });
        await until(`document.querySelector('[role="menuitem"]')`, 8000);
        const menu = await js(`[...document.querySelectorAll('[role="menuitem"]')].map((m) => m.textContent.trim()).join('|')`);
        await js(`[...document.querySelectorAll('[role="menuitem"]')].find((m) => /Delete/.test(m.textContent)).focus()`);
        await key('Enter');
        await until(`document.querySelector('[data-ui="list-views-dialog-confirm"]')`, 8000);
        await clickOn('[data-ui="list-views-dialog-confirm"]');
        const gone = await until(`!document.querySelector('${mine}') && document.activeElement?.dataset.ui === 'list-display-trigger'`, 8000);
        const left = await api('GET', '/me/saved-views', undefined, me.token);
        check(S, 'the saved tab opens again from its page’s own tab, keeping focus, and its menu deletes it, focus on Display', !!reopened && /Rename/.test(menu || '') && gone && left.items.length === 0, { reopened, menu, gone, left: left.items.length });

        // ---------- An admin's tab for everyone (docs/list-navigation.md): saved from the list, taken away from its menu ----------
        // As the owner: a member has no such choice.
        const whoami = await api('GET', '/me', undefined, me.token);
        const confirmIt = async () => {
            if (!(await until(`document.querySelector('[data-ui="confirm-form"]') && document.activeElement?.getAttribute('name') === 'password'`, 3000))) return;
            await typeText(me.password);
            await js(`document.querySelector('[data-ui="confirm-form"] input[name=code]').focus()`);
            await typeText(await nextCode(me));
            await key('Enter');
        };
        if (whoami.permissions.includes('studio.structure') && whoami.account.two_factor) {
            // Its own path each run: a removed tab's page stays, so a second run's would be taken.
            const stamp = Date.now().toString(36);
            const path = `/discussions/best-${stamp}`;
            let tab = `[data-ui="page-tab"][href="${path}"]`;
            // What a guest is served as HTML, read once before so a stale copy would show.
            const guestHtml = () => fetch(API.replace(/\/api\/v1$/, '') + '/discussions', { headers: { accept: 'text/html' } }).then((r) => r.text());
            await guestHtml();
            await ready('/discussions/popular?period=year', '[data-ui="list-display-trigger"]');
            await clickOn('[data-ui="list-display-trigger"]');
            await until(`document.querySelector('[data-ui="list-display"] [data-ui="list-views-save"]')`, 8000);
            await clickOn('[data-ui="list-display"] [data-ui="list-views-save"]');
            await until(`document.activeElement?.dataset.ui === 'list-views-name'`, 8000);
            await send('Input.insertText', { text: `Best ${stamp}` });
            await clickOn('[data-ui="list-views-for"][data-value="everyone"]');
            const slug = await until(`document.querySelector('[data-ui="list-views-slug"]')?.value === 'best-${stamp}' && !document.querySelector('[data-ui="two-factor-notice"]')`, 4000);
            await js(`window.__vts.length = 0`);
            await clickOn('[data-ui="list-views-dialog-confirm"]');
            // A change for everyone asks the session to confirm it's the owner first, as Studio's do.
            await confirmIt();
            const made = await until(`location.pathname === '${path}' && document.querySelector('${tab}')?.getAttribute('aria-current') === 'page' && !document.querySelector('[data-ui="list-views-foot"]') && !document.querySelector('[data-ui="page-tab"][data-saved-view]')`, 10000);
            await sleep(450);
            const madeVts = await records();
            const guest = await fetch(`${API}/layout/resolve?path=/discussions`).then((r) => r.json());
            const forGuests = (guest.header?.tabs ?? []).some((t) => t.target?.path === path) && (await guestHtml()).includes(`href="${path}"`);
            check(S, 'an admin saves the list as a tab for everyone: it opens, current, in at most one transition, and guests see it among the section’s tabs, as HTML too', !!slug && !!made && forGuests && madeVts.length <= 1 && madeVts.every((v) => v.ready === 'ok'), { slug, made, at: await js('location.pathname + location.search'), forGuests, vts: madeVts.map((v) => ({ vt: v.vt, ready: v.ready })) });
            const menuOf = async () => {
                await until(`document.querySelector('${tab}[data-menu]')`, 8000);
                await js(`document.querySelector('${tab}').focus()`);
                await key('F10', { shift: true });
                await until(`document.querySelector('[role="menuitem"]')`, 8000);
                return js(`[...document.querySelectorAll('[role="menuitem"]')].map((m) => m.textContent.trim()).join('|')`);
            };
            const pick = async (what) => {
                await js(`[...document.querySelectorAll('[role="menuitem"]')].find((m) => ${what}.test(m.textContent)).focus()`);
                await key('Enter');
            };
            // The first tab is renamed, never taken away.
            await js(`document.querySelector('[data-ui="page-tab"]').focus()`);
            await key('F10', { shift: true });
            await until(`document.querySelector('[role="menuitem"]')`, 8000);
            const firstMenu = await js(`[...document.querySelectorAll('[role="menuitem"]')].map((m) => m.textContent.trim()).join('|')`);
            await key('Escape');
            await until(`!document.querySelector('[role="menuitem"]')`, 4000);
            // Renamed from its menu while the list is searched (its link has the words then), the tab and the guests' HTML
            // say the new name, and focus stays on it.
            const asIs = tab;
            await clickOn('[data-ui="page-header-search"]');
            await until(`document.activeElement?.dataset.ui === 'list-search-field'`, 4000);
            await send('Input.insertText', { text: 'discussion' });
            tab = `[data-ui="page-tab"][href="${path}?q=discussion"]`;
            await until(`document.querySelector('${tab}')`, 8000);
            const tabMenu = await menuOf();
            await pick('/Rename/');
            await until(`document.activeElement?.dataset.ui === 'list-views-name'`, 8000);
            await js(`document.activeElement.select()`);
            await send('Input.insertText', { text: `Top ${stamp}` });
            await key('Enter');
            await confirmIt();
            const renamed = await until(`document.querySelector('${tab}')?.textContent === 'Top ${stamp}' && document.activeElement === document.querySelector('${tab}')`, 10000);
            const renamedForGuests = (await guestHtml()).includes(`Top ${stamp}`);
            check(S, 'an admin renames a tab for everyone from its menu, focus kept on it, the first tab offering no Remove', /Rename/.test(firstMenu || '') && !/Remove/.test(firstMenu || '') && /Remove/.test(tabMenu || '') && !!renamed && renamedForGuests, { firstMenu, tabMenu, renamed, renamedForGuests, text: await js(`document.querySelector('${tab}')?.textContent`), focused: await js(`document.activeElement?.outerHTML.slice(0, 120)`) });
            await js(`document.querySelector('[data-ui="list-search-clear"]').click()`);
            tab = asIs;
            await until(`document.querySelector('${tab}')`, 8000);
            await menuOf();
            await pick('/Remove/');
            await until(`document.querySelector('[data-ui="list-views-dialog-confirm"]:not([disabled])')`, 8000);
            await clickOn('[data-ui="list-views-dialog-confirm"]');
            await confirmIt();
            const removed = await until(`!document.querySelector('${tab}') && document.activeElement?.dataset.ui === 'list-display-trigger'`, 10000);
            const still = await fetch(`${API}/layout/resolve?path=${path}`).then((r) => r.status);
            const goneForGuests = !(await guestHtml()).includes(`href="${path}"`);
            check(S, 'its menu takes the tab away for everyone, focus on Display, gone from the guests’ HTML, and its address still opens', !!removed && still === 200 && goneForGuests, { removed, still, goneForGuests });
        }

        await listFlow(ctx, { ready, records, one, has, unique });

        // ---------- An item's Back (docs/list-navigation.md): past its own #fragment moves, to the list as it was ----------
        const [filed] = await api('GET', '/discussions/categories', undefined, me.token);
        const talk = await api('POST', '/discussions', { title: 'A discussion to go back from', body_html: '<p>Its body.</p>', category_id: filed.id }, me.token);
        await ready('/discussions?sort=recent', `a[href="/discussions/${talk.id}"]`);
        await clickOn(`a[href="/discussions/${talk.id}"]`);
        const inItem = await until(`location.pathname === '/discussions/${talk.id}' && document.querySelector('[data-ui="item-back"]')`, 8000);
        // The way back is the page's header, over both columns: above the item, not under it.
        const above = await js(`(() => { const u = document.querySelector('.page-head [data-ui="item-up"]')?.getBoundingClientRect(), i = document.querySelector('[data-ui="item-view"]')?.getBoundingClientRect(); return u && i && { bottom: Math.round(u.bottom), item: Math.round(i.top), left: Math.round(i.left - u.left) }; })()`);
        check(S, 'an item’s way back is in the page’s header, above the item', !!above && above.bottom <= above.item, above);
        // A desktop's browser has Back beside the page: the places alone, from the content's edge.
        const onDesktop = await js(`(() => { const h = document.querySelector('.page-head'); return { back: !!h.querySelector('[data-ui="item-back"]').offsetParent, places: Math.round(h.querySelector('.page-head-crumb').getBoundingClientRect().left - h.getBoundingClientRect().left) }; })()`);
        check(S, 'on a desktop it is the places alone, with no Back of the page’s own', !onDesktop.back && onDesktop.places === 0, onDesktop);
        // A tablet's width has it, before the places.
        await viewport(1000, 800, false);
        await sleep(300);
        // Each place has its icon before its name, in its link: its page's, as the sidebar draws it, and its category's, as
        // the categories' list does. The guests' HTML has them too.
        const inside = (svg) => `${svg}?.innerHTML.replace(/ class="[^"]*"/g, '')`;
        const drawn = `(() => {
            const at = [...document.querySelectorAll('[data-ui="item-up"] .page-head-crumb > a')].map((a) => {
                const icon = a.querySelector(':scope > svg'), name = a.querySelector(':scope > span'), i = icon?.getBoundingClientRect(), n = name.getBoundingClientRect();
                return { name: name.textContent, drawn: ${inside('icon')} ?? null, size: i ? Math.round(i.width) : 0, apart: i ? Math.round(n.left - i.right) : null, level: !!i && Math.abs(i.top + i.height / 2 - (n.top + n.height / 2)) <= 1 };
            });
            return at.length === 2 && { at, side: ${inside(`document.querySelector('nav a[href="/discussions"] svg.icon')`)} ?? null, arrow: Math.round(document.querySelector('[data-ui="item-back"] svg').getBoundingClientRect().width) };
        })()`;
        await until(drawn, 4000);
        const places = await js(drawn);
        const guestPlaces = (await fetch(API.replace(/\/api\/v1$/, '') + `/discussions/${talk.id}`, { headers: { accept: 'text/html' } }).then((r) => r.text())).match(/<li class="page-head-crumb"><a [^>]*><svg/g)?.length;
        check(
            S,
            'each place in an item’s way back has its icon before its name, the section’s as the sidebar’s, as large as Back’s, in the guests’ HTML too',
            !!places && places.at[1].name === filed.name && places.at[0].drawn === places.side && places.at.every((p) => p.drawn && p.size === places.arrow && p.apart === 8 && p.level) && guestPlaces === 2,
            { places, guestPlaces },
        );
        await clickOn('[data-ui="item-view"] a[href="#comments"]');
        await sleep(300);
        await js(`window.__vts.length = 0`);
        await clickOn('[data-ui="item-back"]');
        const backed = await until(`location.pathname === '/discussions' && location.search === '?sort=recent'`, 8000);
        await sleep(450);
        const way = await records();
        check(S, 'an item’s Back, after a move to its comments, returns to the list in its order, by one transition back', inItem && backed && way.length <= 1 && way.every((v) => v.vt === 'back' && v.ready === 'ok'), { inItem, backed, vts: way.map((v) => ({ vt: v.vt, ready: v.ready })) });

        // ---------- Nothing failed ----------
        const failed = (await records()).filter((v) => v.ready && v.ready !== 'ok' && v.ready !== 'AbortError');
        const said = [...errors.slice(errorsBefore), ...logs.slice(logsBefore)].filter((e) => /view.?transition|InvalidStateError|duplicate/i.test(e));
        check(S, 'no transition failed, and nothing was logged about one', failed.length === 0 && said.length === 0, { failed, said });

        // The numbers (load/results.md): click to the next view drawn, and to the end of its animation.
        const settle = (r) => (typeof ranOne(r.vts)?.done === 'number' ? ranOne(r.vts).done - r.t0 : null);
        const span = (xs) => [Math.min(...xs.filter((x) => typeof x === 'number')), Math.max(...xs.filter((x) => typeof x === 'number'))];
        const numbers = {
            open: { drawn: median(runs.map((r) => r.opened.drawn)), range: span(runs.map((r) => r.opened.drawn)), animated: median(runs.map((r) => settle(r.opened))), inp: median(runs.map((r) => r.opened.inp)) },
            back: { drawn: median(runs.map((r) => r.back.drawn)), range: span(runs.map((r) => r.back.drawn)), animated: median(runs.map((r) => settle(r.back))) },
            reduced: { open: median(still.map((r) => r.opened.drawn)), back: median(still.map((r) => r.back.drawn)), inp: median(still.map((r) => r.opened.inp)) },
        };
        console.log(`transition timings, ms (median of 5; drawn = click to the first frame showing the next view; inp = the click's Event Timing duration, 0 under 16 ms): ${JSON.stringify(numbers)}`);
    } finally {
        await send('Page.removeScriptToEvaluateOnNewDocument', { identifier: installed?.identifier });
        await media();
        await viewport(1280, 800);
    }
}

/** What una-rs's content actions are worded as in English (the catalog's `row_action.*`), by action and state. */
const CONTENT_WORDS = {
    'social.edit/edit': 'Edit',
    'social.favorite/favorite': 'Add to favorites',
    'social.favorite/favorited': 'Remove from favorites',
    'social.feature/feature': 'Feature',
    'social.feature/featured': 'Remove from featured',
    'social.report/report': 'Report',
    'social.delete/delete': 'Delete',
    'events.rsvp/attend': 'Going',
    'events.rsvp/attending': 'Not going',
};

/** `actions` worded as a menu words them: `lead` first, Delete last. */
const menuWords = (actions, lead = []) => {
    const words = (actions ?? []).map((a) => CONTENT_WORDS[`${a.action}/${a.state}`] ?? `${a.action}/${a.state}`);
    return [...lead, ...words.filter((w) => w !== 'Delete'), ...words.filter((w) => w === 'Delete')];
};

/**
 * The posts and events lists' row menus and a feed card's menu (docs/web-frame.md, "Every kind's row actions"), as
 * `me`, on items `me` and `other` make for it: each menu is what the item's GET answer offers; a write from a row's
 * menu crossfades the row into where it now stands (one transition, `same`, the row alone named `vt-row` on each
 * side) and focus is back on its title; Going is read back, then taken back; Delete asks first and the row leaves.
 */
async function contentRowMenus({ api, js, until, check, send, sleep, key, clickOn, ready, records, me, other }) {
    const S = 'transitions';
    const unique = (names) => !!names && new Set(names).size === names.length;
    const card = (id) => `.card-grid .content-card[data-id="${id}"]`;
    const items = `[...document.querySelectorAll('[data-ui="context-menu"] [role="menuitem"]')]`;
    const menuOf = async (id) => {
        // On the card's foot, past its author: no link there.
        const at = await js(`(() => { const c = document.querySelector('${card(id)}'); c.scrollIntoView({ block: 'center' }); const r = (c.querySelector('.content-card-foot') ?? c).getBoundingClientRect(); return [r.right - 8, r.y + r.height / 2]; })()`);
        await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: at[0], y: at[1] });
        await send('Input.dispatchMouseEvent', { type: 'mousePressed', x: at[0], y: at[1], button: 'right', clickCount: 1, buttons: 2 });
        await send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: at[0], y: at[1], button: 'right', clickCount: 1 });
        await until(`document.querySelector('[data-ui="context-menu"] [role="menuitem"]')`, 4000);
        return js(`${items}.map((e) => e.textContent.trim())`);
    };
    const choose = (label) => js(`${items}.find((e) => e.textContent.trim() === ${JSON.stringify(label)})?.click()`);
    /** The one transition a write from a row's menu ran, and whether focus is back on the row's title. */
    const crossfaded = async (id) => {
        await sleep(600);
        const vts = await records();
        const one = vts.length === 1 && vts[0].ready === 'ok' ? vts[0] : null;
        const faded = !!one && one.vt === 'same' && one.old.includes('vt-row') && one.new.includes('vt-row') && unique(one.old) && unique(one.new);
        const focus = await js(`document.activeElement?.matches('.content-card-title a') && document.activeElement.closest('.content-card')?.dataset.id === ${JSON.stringify(id)}`);
        return { faded, focus, vts: vts.map((v) => ({ vt: v.vt, ready: v.ready, old: v.old, new: v.new })) };
    };
    const soon = new Date(Date.now() + 2 * 86400_000).toISOString();
    const mine = await api('POST', '/posts', { title: 'A post of the row menu check', body_html: '<p>Its body.</p>', audience: 'public' }, me.token);
    const theirs = await api('POST', '/posts', { title: 'Another member’s post of the row menu check', body_html: '<p>Its body.</p>', audience: 'public' }, other.token);
    const meetup = await api('POST', '/events', { title: 'A meetup of the row menu check', body_html: '<p>Come along.</p>', starts_at: soon, timezone: 'UTC', location: 'The hall' }, other.token);

    // ---------- Posts ----------
    await ready('/posts', `document.querySelector('${card(theirs.id)}[data-slot="menu-context-trigger"]')`);
    const postWant = async (id) => menuWords((await api('GET', `/posts/${id}`, undefined, me.token)).actions, ['Copy link']);
    const ownWant = await postWant(mine.id);
    const theirWant = await postWant(theirs.id);
    const ownMenu = await menuOf(mine.id);
    await key('Escape');
    const theirMenu = await menuOf(theirs.id);
    await js(`window.__vts.length = 0`);
    await choose('Add to favorites');
    const told = await until(`document.querySelector('[data-ui="toast"], .toast')`, 4000);
    const post = await crossfaded(theirs.id);
    check(S, 'a write from a post row’s menu crossfades the row into where it now stands, once, with unique names, and focus is back on its title', !!told && post.faded && post.focus, post);
    const afterMenu = await menuOf(theirs.id);
    await key('Escape');
    const favorited = (await api('GET', `/posts/${theirs.id}`, undefined, me.token)).viewer?.favorited === true;
    await menuOf(mine.id);
    await choose('Delete');
    const asked = await until(`document.querySelector('[data-ui="delete-confirm"]')`, 4000);
    if (asked) await clickOn('[data-ui="delete-confirm"]');
    const gone = await until(`!document.querySelector('${card(mine.id)}')`, 6000);
    check(
        S,
        'a post row’s menu is what una-rs offers on it: one’s own edits and deletes, another’s saves; a write is read back and Delete asks first',
        ownMenu.join('|') === ownWant.join('|') && theirMenu.join('|') === theirWant.join('|') && ['Edit', 'Delete'].every((w) => ownMenu.includes(w)) && !ownMenu.includes('Report') && theirMenu.includes('Add to favorites') && afterMenu.includes('Remove from favorites') && favorited && !!asked && gone,
        { ownMenu, ownWant, theirMenu, theirWant, afterMenu, favorited, asked, gone },
    );
    await api('DELETE', `/content/${theirs.id}/favorite`, undefined, me.token);

    // ---------- Events: Going, read back, and taken back ----------
    await ready('/events', `document.querySelector('${card(meetup.id)}[data-slot="menu-context-trigger"]')`);
    const eventOf = () => api('GET', `/events/${meetup.id}`, undefined, me.token);
    const eventWant = menuWords((await eventOf()).actions, ['Copy link']);
    const eventMenu = await menuOf(meetup.id);
    await js(`window.__vts.length = 0`);
    await choose('Going');
    const going = await until(`document.querySelector('[data-ui="toast"], .toast')`, 4000);
    const event = await crossfaded(meetup.id);
    const answered = await eventOf();
    const goingMenu = await menuOf(meetup.id);
    await choose('Not going');
    let withdrawn = null;
    for (let i = 0; i < 30 && withdrawn?.viewer?.rsvp !== null; i++, await sleep(200)) withdrawn = await eventOf();
    await sleep(600);
    const backMenu = await menuOf(meetup.id);
    await key('Escape');
    check(
        S,
        'an event row’s menu offers Going, as una-rs does; pressed, the row crossfades, una-rs has the answer and the menu offers Not going, which takes it back',
        eventMenu.join('|') === eventWant.join('|') &&
            eventMenu.includes('Going') &&
            !!going &&
            event.faded &&
            event.focus &&
            answered.viewer?.rsvp === 'going' &&
            (answered.actions ?? []).some((a) => a.action === 'events.rsvp' && a.state === 'attending') &&
            goingMenu.includes('Not going') &&
            withdrawn?.viewer?.rsvp === null &&
            backMenu.includes('Going'),
        { eventMenu, eventWant, event, rsvp: answered.viewer?.rsvp, goingMenu, withdrawn: withdrawn?.viewer?.rsvp, backMenu },
    );

    // ---------- A feed card's menu: what the feed offers on the item, Save being the bar's own button ----------
    const theirProfile = (await api('GET', '/me', undefined, other.token)).active_profile_id;
    const cardOf = (id) => `[data-ui="feed"][data-feed="timeline.profile"] [data-ui="feed-card"][data-item="${id}"]`;
    await ready(`/people/${theirProfile}`, `document.querySelector('${cardOf(theirs.id)} [data-ui="item-bar"] [data-ui="menu-trigger"]')`);
    const activity = (await api('GET', `/profiles/${theirProfile}/timeline?limit=20`, undefined, me.token)).items.find((a) => a.object.id === theirs.id);
    const feedWant = menuWords((activity?.object.actions ?? []).filter((a) => a.action.startsWith('social.') && a.action !== 'social.favorite'));
    await clickOn(`${cardOf(theirs.id)} [data-ui="item-bar"] [data-ui="menu-trigger"]`);
    await until(`document.querySelector('[data-ui="menu-item"]')`, 4000);
    const feedMenu = await js(`[...document.querySelectorAll('[data-ui="menu-item"]')].map((e) => e.textContent.trim())`);
    await key('Escape');
    check(S, 'a feed card’s menu is what the feed offers on the item, worded as una-rs words it, with no Save beside the bar’s', !!activity && feedMenu.length > 0 && feedMenu.join('|') === feedWant.join('|') && feedMenu.includes('Report') && !feedMenu.includes('Add to favorites'), { feedMenu, feedWant, offered: activity?.object.actions?.map((a) => a.action) });
}
