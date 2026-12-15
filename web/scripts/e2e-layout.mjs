// Layout shift on a member's pages (docs/web-member.md, "What the page draws first"): the home, the viewer's own
// profile and someone else's, a group, an item and the messenger, and the home on a phone, each loaded with an
// empty cache and again with a warm one, over a
// network slow enough that chunks arrive one after another as they do in production. Every shift no input caused
// is summed (stricter than CLS, which keeps the worst window of them) and must stay under BUDGET, the way bundle
// budgets fail; what moved is printed with the sum. Run by scripts/e2e.mjs as whoever the browser's session is (`me`);
// `E2E_ONLY=layout` runs it alone, as the member. It makes no account: a group and a feed post through the API;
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
    try {
        for (const p of pages) {
            await viewport(p.width ?? 1280, p.width ? 844 : 800);
            await send('Network.clearBrowserCache');
            const first = await measure(p.path, p.ready);
            const again = await measure(p.path, p.ready);
            seen[p.width ? `${p.path} at ${p.width} px` : p.path] = { first: first.sum, again: again.sum };
            const what = (m) => `${m.sum}${m.shifts.length ? ` (${m.shifts.map((e) => `${e.value.toFixed(4)} at ${e.at} ms: ${e.moved.join(' ')}`).join('; ')})` : ''}`;
            check(S, `${p.name} (${p.path.replace(/[0-9]{6,}/g, '…')}${p.width ? `, ${p.width} px` : ''}) shifts at most ${BUDGET} on a first load`, first.sum <= BUDGET, what(first));
            check(S, `and on a repeat visit, with the chunks cached`, again.sum <= BUDGET, what(again));
        }
    } finally {
        await send('Network.emulateNetworkConditions', { offline: false, latency: 0, downloadThroughput: -1, uploadThroughput: -1 });
        await viewport(1280, 800);
    }
    console.log(`layout shift by page (first load, repeat): ${JSON.stringify(seen)}`);

    // ---------- An entity's sections keep its header ----------
    for (const [name, path, header, nav] of [
        ['a group', `/groups/${group.id}`, 'group-header', 'group-sections'],
        ['the viewer’s own profile', `/people/${profile}`, 'profile-header', 'profile-sections'],
    ]) {
        await go(path);
        await until(`!!${ui(header)} && !!${ui('feed')}`, 10000);
        // Its place in the page, not in the window: pressing a tab scrolls it into view (as clickOn does, to the middle),
        // which on a page longer than the window moves everything in the window. Measured in the window, a long
        // timeline (the whole run's owner has one) read as a header that moved.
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
        await clickOn(tab('about'));
        const about = await until(`location.pathname.endsWith('/about') && !!document.querySelector('${header === 'group-header' ? '[data-ui="group-about"]' : '[data-ui="profile-section"], .profile-section'}')`, 8000);
        // Measured once the section's view transition is over (docs/web-transitions.md): <html> carries `data-vt` until then.
        await until(`!document.documentElement.hasAttribute('data-vt')`, 3000);
        const onAbout = await js(`({ same: ${ui(header)} === window.__header, box: ${box} === window.__box, was: window.__box, now: ${box}, scroll: [scrollY, document.documentElement.scrollHeight, innerHeight, document.documentElement.clientWidth] })`);
        await clickOn(tab('timeline'));
        const back = await until(`location.pathname === ${JSON.stringify(path)} && !!${ui('feed')}?.offsetParent`, 8000);
        await until(`!document.documentElement.hasAttribute('data-vt')`, 3000);
        const onTimeline = await js(`({ same: ${ui(header)} === window.__header, box: ${box} === window.__box, feed: !!${ui('feed')}?.offsetParent, now: ${box} })`);
        const asked = sent.slice(mark).filter((r) => /\/layout\/resolve/.test(r.url)).length;
        check(S, `${name}: Timeline → About → Timeline keeps the header the same element, in the same place and size, and asks for no page again`, about && back && onAbout.same && onAbout.box && onTimeline.same && onTimeline.box && onTimeline.feed && asked === 0, { about, back, onAbout, onTimeline, asked, before: await js('window.__scroll') });
    }

    // The site's footer for members (frame/footer.tsx): a quiet line under the page (at the window's bottom when the page
    // is shorter, as UNA's and NEO's), beside the sidebar, not over it;
    // out of the way while the home feed loads more as it is scrolled, and under the messenger, which fills the window.
    await viewport(1280, 800);
    await go('/about');
    const quiet = await until(`${ui('site-footer')}?.dataset.style === 'compact' && getComputedStyle(${ui('site-footer')}).display !== 'none'`, 10000);
    const placed = await js(`(() => { const f = ${ui('site-footer')}.getBoundingClientRect(); const rail = document.querySelector('.shell > .rail')?.getBoundingClientRect(); return { left: Math.round(f.left), railEnd: rail ? Math.round(rail.right) : 0, bottom: Math.round(f.bottom + scrollY), end: Math.max(document.documentElement.scrollHeight, innerHeight) }; })()`);
    check(S, "a member sees the compact footer under the page, beside the sidebar, at the window's bottom when the page is shorter", quiet && placed.left >= placed.railEnd && Math.abs(placed.end - placed.bottom) <= 1, placed);
    await go('/');
    await until(`document.querySelectorAll('[data-ui="feed-card"]').length > 0 && !${ui('site-footer')}?.hasAttribute('data-settling')`, 10000);
    const home = await js(`({ endless: !!document.querySelector('main [data-endless]'), shown: !!${ui('site-footer')} && getComputedStyle(${ui('site-footer')}).display !== 'none' })`);
    check(S, 'the home feed hides the footer while it loads more as it is scrolled, and shows it once it ends', home.endless !== home.shown, home);
    await go('/messages');
    await until(ui('messenger'), 10000);
    const chat = await js(`!${ui('site-footer')} || getComputedStyle(${ui('site-footer')}).display === 'none'`);
    check(S, 'the messenger, which fills the window, has no footer under it', chat, chat);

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
    // The same menus through WebMCP (docs/web-ui-sdk.md): the agent's snapshot names both, and its act opens one.
    await clickOn('[data-ui="account-agent-snapshot"]');
    const snap = await until(`(${ui('account-agent-output')}?.textContent ?? '').includes('Account menu, standard') && ${ui('account-agent-output')}.textContent.includes('Account menu, compact')`, 5000);
    await clickOn('[data-ui="account-agent-open"]');
    const opened = await until(`!!document.querySelector('[data-ui="account-menu-specimen"][data-density="compact"] .ui-menu-account:popover-open')`, 5000);
    check(S, 'an agent sees both account menus in its snapshot and opens one with act', snap && opened, { output: (await js(`${ui('account-agent-output')}?.textContent ?? ''`)).slice(0, 600) });
    await key('Escape');
}
