// From a list to an item and back (docs/web-transitions.md, "From a list to an item"), part of E2E_ONLY=transitions:
// a press on a tab whose page is still coming, and then on another; the page being left kept until the item's has come,
// at its scroll, and the item's room after that; the link beside the title that leads to the comments; an item asked
// for as its link is pointed at; the row's title morphing into the item's heading, and Back into the same row, focus
// on its link; an item shown a moment counted as read; a discussion with no replies drawn without a side column.

/** Runs the checks at `/discussions`, for `me`, with `other` as who else writes. `h` has what e2e-transitions.mjs made: `ready`, `records`, `one`, `has`, `unique`. */
export async function listFlow({ api, js, until, check, send, sleep, clickOn, viewport, me, other }, h) {
    const S = 'transitions';
    const long = Array.from({ length: 60 }, (_, i) => `<p>Line ${i + 1} of a long opening post.</p>`).join('');
    const talk = await api('POST', '/discussions', { title: 'A discussion to open from the list', body_html: long }, other.token);
    const quiet = await api('POST', '/discussions', { title: 'A discussion nobody answered', body_html: '<p>Its body.</p>' }, other.token);
    await api('POST', `/content/${talk.id}/comments`, { body: 'A reply to go to.' }, other.token);
    const row = (id) => `.discussion-rows .discussion-row[data-id="${id}"]`;
    const title = (id) => `${row(id)} .discussion-row-title a`;
    const item = (id) => `document.querySelector('[data-ui="member-page"]:not([data-pending]) [data-ui="item-view"][data-id="${id}"]')`;
    /** The page's own requests for a page, each waiting `window.__slow` ms; `window.__asked` counts them. */
    const slowly = () => js(`(() => { window.__asked = []; window.__slow = 0; if (window.__fetch) return; window.__fetch = window.fetch; window.fetch = async (...a) => { const u = String(a[0]?.url ?? a[0]); if (u.includes('/layout/resolve')) { window.__asked.push(decodeURIComponent(u.split('path=')[1] ?? '')); if (window.__slow) await new Promise((r) => setTimeout(r, window.__slow)); } return window.__fetch(...a); }; })()`);
    const open = async (at = '/discussions?sort=recent') => {
        await h.ready(at, row(talk.id));
        await slowly();
    };
    const at = async (selector, dx = 0.5, dy = 0.5) => js(`(() => { const e = document.querySelector(${JSON.stringify(selector)}); e.scrollIntoView({ block: 'center' }); const r = e.getBoundingClientRect(); return [r.x + r.width * ${dx}, r.y + r.height * ${dy}]; })()`);
    const mouse = (type, [x, y], more = {}) => send('Input.dispatchMouseEvent', { type, x, y, ...more });
    const press = async (point) => {
        await mouse('mousePressed', point, { button: 'left', clickCount: 1 });
        await mouse('mouseReleased', point, { button: 'left', clickCount: 1 });
    };
    /** A press by script: no pointer, so nothing is asked for before it. */
    const follow = (selector) => js(`document.querySelector(${JSON.stringify(selector)}).click()`);

    // ---------- Two tabs in a row ----------
    await open('/discussions');
    await js('window.__slow = 700');
    const allRows = await js(`[...document.querySelectorAll('.discussion-rows .discussion-row')].map((r) => r.dataset.id).join()`);
    await follow('[data-ui="page-tab"][href="/discussions/unanswered"]');
    await sleep(150);
    const waiting = await js(`document.querySelector('[data-ui="member-page"]').getAttribute('aria-busy')`);
    await follow('[data-ui="page-tab"][href="/discussions"]');
    await sleep(1100);
    const settled = await js(`({ path: location.pathname, tab: document.querySelector('[data-ui="page-tab"][aria-current="page"]')?.getAttribute('href'), busy: document.querySelector('[data-ui="member-page"]').getAttribute('aria-busy'), rows: [...document.querySelectorAll('.discussion-rows .discussion-row')].map((r) => r.dataset.id).join() })`);
    check(S, 'a tab pressed and then the one before it, while the first was still coming: the second is what shows, with its own rows', waiting === 'true' && settled.path === '/discussions' && settled.tab === '/discussions' && settled.busy === null && settled.rows === allRows, { waiting, ...settled, allRows });

    // ---------- An item not held, slowly: the list stays, then its room ----------
    await open();
    await js(`window.__slow = 900; window.__seen = []; scrollTo(0, 120)`);
    await sleep(150);
    const listed = await js(`({ y: Math.round(scrollY), filter: document.querySelector('[data-ui="page-tab"][aria-current="page"]')?.getAttribute('href') })`);
    await follow(title(talk.id));
    await sleep(120);
    const left = await js(`({ path: location.pathname, y: Math.round(scrollY), row: !!document.querySelector('${row(talk.id)}'), filter: document.querySelector('[data-ui="page-tab"][aria-current="page"]')?.getAttribute('href') })`);
    const roomed = await until(`document.querySelector('[data-ui="member-page"][data-pending] .page-head [data-ui="item-back"]') && scrollY === 0`, 700);
    const whole = await until(item(talk.id), 6000);
    check(S, 'an item that is slow to come: the list stays as it was, at its scroll and under its tab, then the item’s room with its way back, then the item', left.path === `/discussions/${talk.id}` && left.row && left.y === listed.y && left.filter === listed.filter && roomed && whole, { listed, left, roomed, whole });

    // ---------- The title morphs, the scroll is the item's own, and Back returns to the row and its link ----------
    await open();
    await js(`document.querySelector('${row(talk.id)}').scrollIntoView({ block: 'center' })`);
    await sleep(200);
    const was = await js(`({ y: Math.round(scrollY), top: Math.round(document.querySelector('${row(talk.id)}').getBoundingClientRect().top) })`);
    await clickOn(title(talk.id));
    await until(item(talk.id), 8000);
    await sleep(500);
    const opening = await h.records();
    const o = opening[0];
    check(S, 'a discussion’s row → its page: one transition, forward, from the list where it was, its title into the heading, no name twice', h.one(opening, 'forward') && h.has(o.old, 'vt-title') && h.has(o.new, 'vt-title') && h.unique(o.old) && h.unique(o.new) && Math.abs(o.oldY - was.y) <= 2 && (await js('scrollY')) === 0, { was, vts: opening });
    // Shown for a second, it has been read.
    let read = null;
    for (let i = 0; i < 20 && !(read?.seen && read.unread_replies === 0); i++) {
        await sleep(200);
        read = (await api('GET', `/discussions/${talk.id}`, undefined, me.token)).viewer;
    }
    await js(`window.__vts.length = 0; history.back()`);
    await until(`document.querySelector('${row(talk.id)}')`, 8000);
    await sleep(500);
    const closing = await h.records();
    const c = closing[0];
    const back = await js(`({ y: Math.round(scrollY), top: Math.round(document.querySelector('${row(talk.id)}').getBoundingClientRect().top), focus: document.activeElement === document.querySelector('${title(talk.id)}') })`);
    check(S, 'Back takes the heading into the same row, at its place, focus on the link it was opened by', h.one(closing, 'back') && h.has(c.old, 'vt-title') && h.has(c.new, 'vt-title') && Math.abs(back.top - was.top) <= 2 && back.focus, { was, back, vts: closing });
    check(S, 'a discussion in view for a second is read', !!read?.seen && read.unread_replies === 0, read);

    // ---------- Beside the title, and the replies ----------
    await open();
    const beside = await at(row(talk.id), 0.6, 0.25);
    const over = await js(`document.elementFromPoint(${beside[0]}, ${beside[1]})?.closest('a')?.getAttribute('href') ?? null`);
    await mouse('mouseMoved', beside);
    await press(beside);
    const byRow = await until(`location.pathname === '/discussions/${talk.id}' && ${item(talk.id)}`, 8000);
    check(S, 'a press anywhere on a row opens it', over === `/discussions/${talk.id}` && byRow, { over, byRow });
    await open();
    await clickOn(`${row(talk.id)} [data-ui="discussion-replies"]`);
    await until(item(talk.id), 8000);
    await sleep(700);
    const thread = await js(`(() => { const c = document.getElementById('comments'); const r = c.getBoundingClientRect(); return { hash: location.hash, y: Math.round(scrollY), top: Math.round(r.top), room: innerHeight, end: innerHeight + scrollY >= document.documentElement.scrollHeight - 1, focus: document.activeElement === c }; })()`);
    check(S, 'a row’s replies lead to the comments: they are in view, under the header, with focus', thread.hash === '#comments' && thread.y > 0 && thread.top >= 0 && (thread.top < thread.room / 4 || (thread.end && thread.top < thread.room)) && thread.focus, thread);

    // ---------- Asked for as its link is pointed at ----------
    await open();
    await mouse('mouseMoved', [2, 2]);
    const rest = await at(title(quiet.id));
    await mouse('mouseMoved', rest);
    const early = await until(`window.__asked.length === 1`, 1500);
    await press(rest);
    await until(item(quiet.id), 8000);
    const asked = await js('window.__asked');
    check(S, 'the pointer resting on a row asks for its page, and the press asks for nothing more', early && asked.length === 1 && asked[0] === `/discussions/${quiet.id}`, { early, asked });
    const alone = await js(`({ side: !!document.querySelector('.layout-side'), layout: document.querySelector('[data-ui="member-page"]').dataset.layout })`);
    const asHtml = await fetch(`${await js('location.origin')}/discussions/${quiet.id}`, { headers: { accept: 'text/html' } }).then((r) => r.text());
    check(S, 'a discussion nobody answered has no side column, as the app and una-rs draw it', !alone.side && alone.layout === 'single' && !/<aside class="layout-side"/.test(asHtml) && !/data-layout="sidebar_right"/.test(asHtml), alone);

    // ---------- A move back that isn't one between sections ----------
    await h.ready('/feed', '[data-ui="feed-card"] a.when');
    await clickOn('[data-ui="feed-card"] a.when');
    await until(`document.querySelector('[data-ui="item-view"]')?.dataset.whole !== undefined`, 8000);
    await sleep(450);
    await js(`window.__vts.length = 0; history.back()`);
    await until(`location.pathname === '/feed' && document.querySelector('[data-ui="feed-card"]')`, 8000);
    await sleep(500);
    const home = await h.records();
    check(S, 'Back from an item to the feed is a move back, not one between the sidebar’s sections', home.length === 1 && home[0].vt === 'back', home.map((v) => ({ vt: v.vt, ready: v.ready })));

    // ---------- An event from a feed: its header comes whole, not over the feed's copy, which lacks its cover and its day ----------
    const meeting = await api('POST', '/events', { title: 'A meeting to open from the feed', body_html: '<p>Its body.</p>', starts_at: '2027-03-01T18:00:00Z', timezone: 'UTC' }, me.token);
    const card = `[data-ui="feed-card"][data-item="${meeting.id}"]`;
    for (let i = 0; i < 20 && !(await api('GET', '/feeds/home', undefined, me.token)).items?.some((a) => a.object?.id === meeting.id); i++) await sleep(250);
    await h.ready('/feed', `${card} a.when`);
    await slowly();
    await js(`window.__slow = 150; window.__heads = []; (function look() { const h = document.querySelector('.page-head[data-subject="event"] h1'); if (h) window.__heads.push(h.textContent.trim()); if (document.querySelector('[data-pending]')) window.__heads.push('room'); window.__look = requestAnimationFrame(look); })()`);
    await follow(`${card} a.when`);
    await until(item(meeting.id), 8000);
    await sleep(300);
    const heads = await js(`(cancelAnimationFrame(window.__look), [...new Set(window.__heads)])`);
    check(S, 'an event opened from the feed: the feed stays until its page comes, whose header is whole from its first frame', heads.length === 1 && heads[0].includes('A meeting to open from the feed'), heads);
    await api('DELETE', `/events/${meeting.id}`, undefined, me.token);
    await viewport(1280, 800);
}
