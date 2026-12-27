// Layout shift on a member's pages (docs/web-member.md, "What the page draws first"): the home, the viewer's own
// profile and someone else's, a group, an item and the messenger, and the home on a phone, each loaded with an
// empty cache and again with a warm one, over a
// network slow enough that chunks arrive one after another as they do in production. Every shift no input caused
// is summed (stricter than CLS, which keeps the worst window of them) and must stay under BUDGET, the way bundle
// budgets fail; what moved is printed with the sum. Run by scripts/e2e.mjs as the owner (`me`);
// `E2E_ONLY=layout` runs it alone. It makes no account: a group and a feed post through the API;
// the other profile is `other`'s, the run's second member.
//
// Then an entity's sections (docs/web-member-groups.md, "One page per group"): on a group's page and on the
// viewer's profile, Timeline → About → Timeline by the header's links keeps the header the same element, at the
// same place in the page and the same size (measured once the header has settled and the section's view transition
// is over), and asks for no page again.

/** The most a page may shift, summed over its load. */
export const BUDGET = 0.02;

export async function layoutChecks(ctx) {
    const { api, go, js, until, check, ui, send, sleep, viewport, clickOn, key, sent, me, other } = ctx;
    const S = 'layout';
    const profile = (await api('GET', '/me', undefined, me.token)).active_profile_id;
    const theirs = (await api('GET', '/me', undefined, other.token)).active_profile_id;
    const group = await api('POST', '/groups', { display_name: 'Group of the layout check' }, me.token);
    const post = await api('POST', '/feed-posts', { body_html: '<p>A post of the layout check</p>' }, me.token);
    const pages = [
        { name: 'the home', path: '/', ready: `document.querySelectorAll('[data-ui="feed-card"]').length > 0 && !!${ui('member-home')}` },
        { name: 'the viewer’s own profile', path: `/people/${profile}`, ready: `!!${ui('profile-header')} && !!${ui('feed')}` },
        { name: 'someone else’s profile', path: `/people/${theirs}`, ready: `!!${ui('profile-header')} && !!${ui('feed')}` },
        { name: 'a group', path: `/groups/${group.id}`, ready: `!!${ui('group-header')} && !!${ui('feed')}` },
        { name: 'an item', path: `/feed-posts/${post.object.id}`, ready: `!!${ui('item-view')}` },
        { name: 'the messenger', path: '/messages', ready: `!!${ui('messenger')}` },
        { name: 'the home on a phone', path: '/', ready: `document.querySelectorAll('[data-ui="feed-card"]').length > 0`, width: 390 },
    ];

    /** Loads `path`, waits for `ready` and then for a second with no shift, and answers what shifted. */
    async function measure(path, ready) {
        await go(path);
        await until(ready, 10000);
        let seen = -1;
        for (let quiet = 0; quiet < 1000; ) {
            const n = await js(`window.__shifts.length`);
            quiet = n === seen ? quiet + 250 : 0;
            seen = n;
            await sleep(250);
        }
        const shifts = await js(`window.__shifts`);
        return { sum: Math.round(shifts.reduce((s, e) => s + e.value, 0) * 10000) / 10000, shifts };
    }

    // Every response 120 ms later: a chunk asked for after another arrives a round trip after it, as over the internet.
    await send('Network.emulateNetworkConditions', { offline: false, latency: 120, downloadThroughput: -1, uploadThroughput: -1 });
    const seen = {};
    // Where the sidebar's Search and account rows are in each frame, from the first that draws them until Create has come.
    const { identifier } = await send('Page.addScriptToEvaluateOnNewDocument', {
        source: `window.__foot = []; (function frame() {
            const at = ['.rail-foot [data-ui="palette-open"]', '.rail-foot [data-ui="menu-trigger"]'].map((q) => document.querySelector(q)?.getBoundingClientRect().top ?? null);
            const last = window.__foot.at(-1);
            if (at[0] !== null && (!last || last.join() !== at.join())) window.__foot.push(at);
            requestAnimationFrame(frame);
        })()`,
    });
    let footMoves;
    try {
        for (const p of pages) {
            await viewport(p.width ?? 1280, p.width ? 844 : 800);
            await send('Network.clearBrowserCache');
            const first = await measure(p.path, p.ready);
            const again = await measure(p.path, p.ready);
            if (p.path === '/' && !p.width) {
                await until(`document.querySelector('.rail .rail-create')`, 8000);
                await sleep(100);
                footMoves = await js(`window.__foot`);
            }
            seen[p.width ? `${p.path} at ${p.width} px` : p.path] = { first: first.sum, again: again.sum };
            const what = (m) => `${m.sum}${m.shifts.length ? ` (${m.shifts.map((e) => `${e.value.toFixed(4)} at ${e.at} ms: ${e.moved.join(' ')}`).join('; ')})` : ''}`;
            check(S, `${p.name} (${p.path.replace(/[0-9]{6,}/g, '…')}${p.width ? `, ${p.width} px` : ''}) shifts at most ${BUDGET} on a first load`, first.sum <= BUDGET, what(first));
            check(S, `and on a repeat visit, with the chunks cached`, again.sum <= BUDGET, what(again));
        }
    } finally {
        await send('Page.removeScriptToEvaluateOnNewDocument', { identifier });
        await send('Network.emulateNetworkConditions', { offline: false, latency: 0, downloadThroughput: -1, uploadThroughput: -1 });
        await viewport(1280, 800);
    }
    check(S, "the sidebar's Search and account rows stay where they are first drawn while Create's code comes", footMoves?.length > 0 && [0, 1].every((i) => new Set(footMoves.map((at) => at[i]).filter((y) => y !== null)).size === 1), footMoves);
    console.log(`layout shift by page (first load, repeat): ${JSON.stringify(seen)}`);

    // ---------- An entity's sections keep its header ----------
    const meetup = await api('POST', '/events', { title: 'Meetup of the layout check', body_html: '<p>Come along.</p>', starts_at: '2027-02-01T18:00:00Z', timezone: 'UTC' }, me.token);
    for (const [name, path, header, nav, [to, there], [from, here]] of [
        ['a group', `/groups/${group.id}`, 'group-header', 'group-sections', ['about', '[data-ui="group-about"]'], ['timeline', '[data-ui="feed"]']],
        ['the viewer’s own profile', `/people/${profile}`, 'profile-header', 'profile-sections', ['about', '[data-ui="profile-section"], .profile-section'], ['timeline', '[data-ui="feed"]']],
        ['an event', `/events/${meetup.id}`, 'event-header', 'event-sections', ['attendees', '.block-attendees'], ['details', '[data-ui="item-view"]']],
    ]) {
        await go(path);
        await until(`!!${ui(header)} && !!document.querySelector('${here}')`, 10000);
        // Its place in the page, not in the window: pressing a tab scrolls it into view (as clickOn does, to the middle),
        // which on a page longer than the window moves everything in the window. Measured in the window, a long
        // timeline (the owner has one after Studio's scenarios) read as a header that moved.
        const box = `JSON.stringify((({ x, y, width, height }) => ({ x: x + scrollX, y: y + scrollY, width, height }))(${ui(header)}.getBoundingClientRect()))`;
        // The header as it ends, before it is measured: nothing in it busy (a profile's actions wait for its
        // connections), and its box the same for 300 ms. Measured as it came, a header still filling in read as moved.
        await until(`!${ui(header)}.querySelector('[aria-busy="true"]')`, 8000);
        for (let seen = '', same = 0; same < 300; same += 50) {
            const now = await js(box);
            if (now !== seen) same = -50;
            seen = now;
            await sleep(50);
        }
        await js(`window.__header = ${ui(header)}; window.__box = ${box}; window.__scroll = [scrollY, document.documentElement.scrollHeight, innerHeight, document.documentElement.clientWidth]`);
        const mark = sent.length;
        const tab = (section) => `[data-ui="${nav}"] a[data-section="${section}"]`;
        await clickOn(tab(to));
        const about = await until(`location.pathname.endsWith('/${to}') && !!document.querySelector('${there}')`, 8000);
        // Measured once the section's view transition is over (docs/web-transitions.md): <html> carries `data-vt` until then.
        await until(`!document.documentElement.hasAttribute('data-vt')`, 3000);
        const onAbout = await js(`({ same: ${ui(header)} === window.__header, box: ${box} === window.__box, was: window.__box, now: ${box}, scroll: [scrollY, document.documentElement.scrollHeight, innerHeight, document.documentElement.clientWidth] })`);
        await clickOn(tab(from));
        const back = await until(`location.pathname === ${JSON.stringify(path)} && !!document.querySelector('${here}')?.offsetParent`, 8000);
        await until(`!document.documentElement.hasAttribute('data-vt')`, 3000);
        const onTimeline = await js(`({ same: ${ui(header)} === window.__header, box: ${box} === window.__box, feed: !!document.querySelector('${here}')?.offsetParent, now: ${box} })`);
        const asked = sent.slice(mark).filter((r) => /\/layout\/resolve/.test(r.url)).length;
        check(S, `${name}: ${from} → ${to} → ${from} keeps the header the same element, in the same place and size, and asks for no page again`, about && back && onAbout.same && onAbout.box && onTimeline.same && onTimeline.box && onTimeline.feed && asked === 0, { about, back, onAbout, onTimeline, asked, before: await js('window.__scroll') });
    }

    // Scrolled a little, a tall header (a person's) turns compact and keeps its room: what is under it stays in place.
    // Its room given a layout late, the browser scrolled the page back to its top and everything under it jumped.
    await go(`/people/${profile}`);
    await until(`!!${ui('profile-header')} && !!${ui('feed')} && !${ui('profile-header')}.querySelector('[aria-busy="true"]')`, 10000);
    await js(`${ui('feed')}.style.minHeight = '3000px'`);
    await sleep(200);
    const under = `({ y: scrollY, at: Math.round(${ui('feed')}.getBoundingClientRect().top + scrollY), compact: ${ui('profile-header')}.hasAttribute('data-compact') })`;
    const unscrolled = await js(under);
    await js(`scrollTo(0, 24)`);
    const compacted = await until(`${ui('profile-header')}.hasAttribute('data-compact')`, 3000);
    await sleep(400);
    const scrolled = await js(under);
    check(S, 'a tall header turning compact near the top of the page moves nothing under it', !unscrolled.compact && compacted && scrolled.y === 24 && Math.abs(scrolled.at - unscrolled.at) <= 1, { unscrolled, scrolled });

    // A member whose navigation runs vertically (the sidebar) has no footer (frame/footer.tsx): the account menu's foot
    // holds the footer's links and its display tools, as UNA's account popup repeats its footer.
    await viewport(1280, 800);
    await go('/about');
    await until(`document.querySelector('.shell')?.dataset.layout === 'rail' && ${ui('menu-trigger')}`, 10000);
    await sleep(500);
    const none = await js(`!${ui('site-footer')}`);
    await clickOn('[data-ui="menu-trigger"]');
    await until(`document.querySelector('.ui-menu-foot')`, 5000);
    const foot = await js(`({ links: [...document.querySelectorAll('.ui-menu-foot-links a')].map((a) => a.getAttribute('href')), tools: [...document.querySelectorAll('.ui-menu-foot-tools [data-ui^="account-"]')].map((e) => e.dataset.ui) })`);
    check(S, "a member with the sidebar has no footer; the account menu's foot has its links and the display tools", none && ['/about', '/terms', '/privacy'].every((h) => foot.links.includes(h)) && foot.tools.includes('account-theme') && foot.tools.includes('account-access'), { none, ...foot });
    await key('Escape');
    await go('/messages');
    await until(ui('messenger'), 10000);
    const chat = await js(`!${ui('site-footer')} || getComputedStyle(${ui('site-footer')}).display === 'none'`);
    check(S, 'the messenger, which fills the window, has no footer under it', chat, chat);

    // The sidebar as icons alone (frame/nav.css): every row's icon, and the site's mark, in the middle of the rail, whether it is
    // icons alone because the window is under 1024 px or because it was folded, and both at once, which twice put each icon
    // 6 px right of its row (the folded rows' start padding added to the centring).
    const centred = () =>
        js(`(() => {
            const rail = document.querySelector('.rail');
            if (!rail) return { rail: false };
            const mid = (b) => b.left + b.width / 2;
            const r = rail.getBoundingClientRect();
            const railMid = r.left + (r.width - (rail.offsetWidth - rail.clientWidth)) / 2;
            const off = [...rail.querySelectorAll('.u-tab')]
                .filter((e) => e.offsetParent && getComputedStyle(e).display !== 'none')
                .map((row) => {
                    const b = row.getBoundingClientRect();
                    const icon = row.querySelector('svg, .nav-icon, .avatar, img')?.getBoundingClientRect();
                    return { row: row.dataset.ui ?? '', rowOff: Math.round(mid(b) - railMid), iconOff: icon ? Math.round(mid(icon) - mid(b)) : 0 };
                })
                .filter((x) => Math.abs(x.rowOff) > 1 || Math.abs(x.iconOff) > 1);
            const mark = rail.querySelector('.brand-mark')?.getBoundingClientRect();
            return { off, mark: mark ? Math.round(mid(mark) - railMid) : 0 };
        })()`);
    const isCentred = (m) => m.off?.length === 0 && Math.abs(m.mark) <= 1;
    const folded = () => js(`'folded' in document.querySelector('.shell').dataset`);
    await go('/discussions');
    await until(`document.querySelector('.shell')?.dataset.layout === 'rail'`, 10000);
    if (await folded()) await clickOn('.rail .rail-edge');
    await viewport(768, 1024);
    await sleep(400);
    const narrow = await centred();
    await viewport(1280, 800);
    await sleep(300);
    await clickOn('.rail .rail-edge');
    await sleep(500);
    const byChoice = await centred();
    await viewport(768, 1024);
    await sleep(400);
    const both = await centred();
    await viewport(1280, 800);
    await sleep(300);
    if (await folded()) await clickOn('.rail .rail-edge');
    // Under a finger, on a tablet wide enough for the whole sidebar: its edge folds it and unfolds it there too, as
    // nothing else does, and it is wide enough to hit without covering the rows' icons.
    await viewport(1180, 820);
    await send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
    const byFinger = [];
    for (let i = 0; i < 2; i++) {
        await sleep(400);
        const e = await js(`(() => {
            const e = document.querySelector('.rail .rail-edge'), r = e.getBoundingClientRect(), y = r.top + 300;
            const icon = document.querySelector('.rail .nav-item .nav-icon').getBoundingClientRect();
            return { coarse: matchMedia('(pointer: coarse)').matches, wide: Math.round(r.width), clear: icon.right <= r.left, x: r.left + r.width / 2, y, top: document.elementFromPoint(r.left + r.width / 2, y) === e };
        })()`);
        await send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: e.x, y: e.y }] });
        await send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
        await sleep(400);
        byFinger.push({ ...e, folded: await folded() });
    }
    await send('Emulation.setTouchEmulationEnabled', { enabled: false });
    await viewport(1280, 800);
    await sleep(300);
    check(
        S,
        "under a finger the sidebar's edge is 16 px wide, clear of the rows' icons, and a tap on it folds the sidebar and another unfolds it",
        byFinger.every((f) => f.coarse && f.wide === 16 && f.clear && f.top) && byFinger[0].folded && !byFinger[1].folded,
        byFinger,
    );
    // Its foot: Create under Search, and the account's face at its token's size, in both densities, centred where the
    // rows' icons are, so folding moves neither it nor its words' start.
    await until(`document.querySelector('.rail .rail-create')`, 8000);
    const footIn = (density) =>
        js(`(async () => {
            const root = document.documentElement;
            const was = root.dataset.density;
            if (${JSON.stringify(density)} === 'compact') root.dataset.density = 'compact';
            else delete root.dataset.density;
            await new Promise((r) => setTimeout(r, 400));
            const box = (q) => document.querySelector('.rail ' + q).getBoundingClientRect();
            const [search, create, face] = [box('[data-ui="palette-open"]'), box('.rail-create'), box('.rail-foot .avatar')];
            const [icon, account] = [box('[data-ui="palette-open"] .nav-icon'), box('.rail-foot [data-ui="menu-trigger"]')];
            const words = (q) => box(q + ' .nav-label').left;
            const out = {
                order: [...document.querySelectorAll('.rail .rail-foot > *')].map((e) => e.dataset.ui),
                under: Math.round(create.top - search.bottom),
                face: [face.width, face.height, parseFloat(getComputedStyle(root).getPropertyValue('--avatar-rail'))],
                off: [face.left + face.width / 2 - icon.left - icon.width / 2, face.top + face.height / 2 - account.top - account.height / 2].map(Math.round),
                row: Math.round(account.height - search.height),
                words: ['.rail-create', '[data-ui="bell-trigger"]', '[data-ui="menu-trigger"]'].map((q) => Math.round(words(q) - words('[data-ui="palette-open"]'))),
            };
            if (was === undefined) delete root.dataset.density;
            else root.dataset.density = was;
            return out;
        })()`);
    const feet = [await footIn('standard'), await footIn('compact')];
    check(
        S,
        "the sidebar's foot is Search, Create, the notifications and the account, whose face is 32 px, 28 compact, centred where the rows' icons are, every row's words in line",
        feet.every((f, i) => f.order.join() === 'palette-open,create-slot,bell-trigger,menu-trigger' && f.under >= 0 && f.under <= 8 && f.face.every((v) => v === [32, 28][i]) && f.off.every((v) => v === 0) && f.row === 0 && f.words.every((v) => v === 0)),
        feet,
    );
    check(S, 'the sidebar as icons alone centres every icon and the mark: under 1024 px, folded, and folded under 1024 px', isCentred(narrow) && isCentred(byChoice) && isCentred(both), { narrow, byChoice, both });

    // Sizes come from tokens (docs/web-controls.md): /ui draws the app's own account menu, standard and compact, and
    // measures each open menu against the tokens it takes; every part must match in both.
    await viewport(1280, 800);
    await go('/ui/overlays');
    const columns = await until(`document.querySelectorAll('[data-ui="account-menu-specimen"] [data-ui="menu-trigger"]').length === 2`, 10000);
    const measured = {};
    for (const density of ['standard', 'compact']) {
        const col = `document.querySelector('[data-ui="account-menu-specimen"][data-density="${density}"]')`;
        await clickOn(`[data-ui="account-menu-specimen"][data-density="${density}"] [data-ui="menu-trigger"]`);
        await until(`${col}.querySelectorAll('tbody tr[data-ok]').length > 0`, 5000);
        await sleep(300);
        measured[density] = await js(`[...${col}.querySelectorAll('tbody tr')].map((tr) => ({ part: tr.children[0].textContent, want: tr.children[2].textContent, got: tr.children[3].textContent, ok: tr.dataset.ok }))`);
        await key('Escape');
        await sleep(300);
    }
    const all = [...measured.standard, ...measured.compact];
    const differ = measured.standard.some((r, i) => r.want !== measured.compact[i]?.want);
    // Compact applies only to a fine pointer (a touch screen keeps 44 px targets); a browser without one draws both alike.
    const fine = await js(`matchMedia('(pointer: fine)').matches`);
    check(S, 'the account menu in /ui measures to its tokens, standard and compact, which differ only for a fine pointer', columns && all.length > 0 && all.every((r) => r.ok === 'true') && differ === fine, { fine, ...measured });
    // React and votes (docs/web-controls.md, "An item's actions"): one height a bar, the token's; the choice opens over it.
    const heights = await js(`[...document.querySelectorAll('[data-ui="reactions-bar"]')].map((b) => { const token = getComputedStyle(b).getPropertyValue(b.dataset.size === 'mini' ? '--control-xs' : '--control-sm').trim(); return { size: b.dataset.size, token, got: [...b.querySelectorAll('.button-group')].map((g) => g.getBoundingClientRect().height + 'px') }; })`);
    check(S, 'React and votes in /ui are one height, their token’s, standard and compact, on an item and a comment, and where no reaction may be given', heights.length === 8 && heights.every((h) => h.got.length === 2 && h.got.every((g) => g === h.token)), heights);
    // The cover's crop dialog (docs/web-controls.md, "Placing a cover"), the app's own: Apply answers the part in the frame.
    await clickOn('[data-ui="overlays-cover-crop"]');
    const placing = await until(ui('cover-crop-stage'), 8000);
    await sleep(400);
    await clickOn('[data-ui="cover-crop-apply"]');
    const cropped = await until(`${ui('overlays-last')}?.textContent.includes('Cover placed') && !${ui('cover-crop-stage')}`, 8000);
    check(S, 'the cover’s crop dialog opens in /ui, and Apply answers the file it made', placing && cropped, await js(`${ui('overlays-last')}?.textContent`));
    // The same menus through WebMCP (docs/web-ui-sdk.md): the agent's snapshot names both, and its act opens one.
    await clickOn('[data-ui="account-agent-snapshot"]');
    const snap = await until(`(${ui('account-agent-output')}?.textContent ?? '').includes('Account menu, standard') && ${ui('account-agent-output')}.textContent.includes('Account menu, compact')`, 5000);
    await clickOn('[data-ui="account-agent-open"]');
    const opened = await until(`!!document.querySelector('[data-ui="account-menu-specimen"][data-density="compact"] .ui-menu-account:popover-open')`, 5000);
    check(S, 'an agent sees both account menus in its snapshot and opens one with act', snap && opened, { output: (await js(`${ui('account-agent-output')}?.textContent ?? ''`)).slice(0, 600) });
    await key('Escape');
}
