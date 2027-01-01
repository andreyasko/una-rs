// The sections' lists have one header and one width (docs/list-navigation.md, "One header"): title, tabs and Search in
// the same places at the same sizes, the page 1280 px, nothing moving from tab to tab, every tab showing its own list,
// in the guests' HTML as in the app. Run by scripts/e2e.mjs in the owner's session; `E2E_ONLY=sections` runs it alone.

const SECTIONS = ['/discussions', '/posts', '/photos', '/videos', '/files', '/albums', '/events', '/groups', '/people'];

/** Runs the checks in a session that stays signed in. */
export async function sectionChecks({ api, admin, js, until, go, check, send, sleep, viewport, words }) {
    const S = 'sections';
    await viewport(1600, 900);
    const settled = (path) => until(`document.documentElement.dataset.ready !== undefined && !document.querySelector('[data-pending]') && location.pathname === '${path}' && document.querySelector('[data-ui="page-tab"][aria-current]')?.getAttribute('href') === '${path}'`, 10000);
    const drawn = () => js(`(() => {
        const box = (sel) => { const r = document.querySelector(sel)?.getBoundingClientRect(); return r && [r.left, r.top, r.width, r.height].map(Math.round).join(); };
        const page = document.querySelector('.layout-page'), style = getComputedStyle(page), search = document.querySelector('[data-ui="page-header-search"]');
        return {
            max: style.maxInlineSize, width: Math.round(page.getBoundingClientRect().width),
            header: box('.page-head'), row: box('.page-head-row'), icon: box('.page-head-icon'), tabs: box('.page-head-tabs')?.split(',').filter((_, i) => i !== 2).join(),
            title: document.querySelector('.page-head h1.page-head-title')?.textContent, titles: document.querySelectorAll('h1').length,
            search: search?.tagName, body: Math.round(document.querySelector('.layout-main').getBoundingClientRect().top),
        };
    })()`);
    const seen = {};
    for (const path of SECTIONS) {
        await go(path);
        await settled(path);
        await sleep(250);
        seen[path] = await drawn();
    }
    const first = seen[SECTIONS[0]];
    const same = (k) => SECTIONS.every((p) => seen[p][k] === first[k]);
    check(S, 'every section’s page is 1280 px wide', first.max === '1280px' && first.width === 1280 && same('width') && same('max'), Object.fromEntries(SECTIONS.map((p) => [p, [seen[p].max, seen[p].width]])));
    check(S, 'every section’s header has its parts in the same places at the same sizes, over a list that starts at the same line', ['header', 'row', 'icon', 'tabs', 'body'].every((k) => first[k] && same(k)), first);
    check(S, 'with the section’s name as the page’s one title, and a Search that opens in its place', SECTIONS.every((p) => seen[p].title && seen[p].titles === 1 && seen[p].search === 'BUTTON'), Object.fromEntries(SECTIONS.map((p) => [p, [seen[p].title, seen[p].titles, seen[p].search]])));

    // Display is the first thing on the tabs' line, where the list has views, and nothing but tabs comes after it.
    const lines = {};
    for (const path of ['/discussions', '/posts', '/photos', '/videos', '/files', '/albums']) {
        await go(path);
        await settled(path);
        lines[path] = await js(`(() => {
            const line = document.querySelector('.page-head-tabs'), at = (el) => el.getBoundingClientRect();
            const display = line.querySelector('[data-ui="list-display-trigger"]'), tabs = [...line.querySelectorAll('.u-tab')];
            return {
                first: line.querySelector('a, button') === display && Math.round(at(display).left - at(line).left) === 0,
                gaps: [at(tabs[0]).left - at(display).right, at(tabs[1]).left - at(tabs[0]).right].map(Math.round).join(),
                others: [...line.querySelectorAll('button')].filter((b) => b !== display).length,
            };
        })()`);
    }
    check(S, 'Display is first on the tabs’ line, as far from them as they are from each other, and no other button is there', Object.values(lines).every((l) => l.first && l.others === 0 && l.gaps === '8,8'), lines);

    // The title's line and the tabs are 16 px apart, 12 in compact density (a mouse's alone); what makes something new is
    // a secondary capsule with a plus and the module's word, on every section that has one.
    const look = async (path) => {
        await go(path);
        await settled(path);
        const at = () => js(`(() => {
            const row = document.querySelector('.page-head-row').getBoundingClientRect(), tabs = document.querySelector('.page-head-tabs').getBoundingClientRect();
            const a = document.querySelector('[data-ui="page-header-action"]'), style = a && getComputedStyle(a), rest = document.querySelector('[data-ui="page-header-search"]');
            return { gap: Math.round(tabs.top - row.bottom), action: a && { label: a.textContent.trim(), plain: style.backgroundColor === getComputedStyle(rest).backgroundColor, capsule: parseFloat(style.borderTopLeftRadius) >= a.offsetHeight / 2, plus: a.querySelector('svg')?.innerHTML.match(/ d="[^"]+"/g)?.join() ?? null } };
        })()`);
        await sleep(300);
        const regular = await at();
        await js(`(document.documentElement.dataset.density = 'compact', 1)`);
        await sleep(400);
        const dense = await at();
        await js(`(delete document.documentElement.dataset.density, 1)`);
        return { regular, dense: dense.gap };
    };
    const looks = {};
    for (const path of SECTIONS) looks[path] = await look(path);
    const fine = await js(`matchMedia('(pointer: fine)').matches`);
    check(S, 'every section’s title line and tabs are 16 px apart, 12 in compact density', SECTIONS.every((p) => looks[p].regular.gap === 16 && looks[p].dense === (fine ? 12 : 16)), { fine, gaps: Object.fromEntries(SECTIONS.map((p) => [p, [looks[p].regular.gap, looks[p].dense]])) });
    const makes = { '/discussions': 'discussion', '/posts': 'post', '/photos': 'photos', '/videos': 'video', '/files': 'file', '/albums': 'album', '/events': 'event', '/groups': 'group' };
    check(
        S,
        'and what makes something new is a secondary capsule with a plus and the module’s word',
        Object.entries(makes).every(([p, k]) => {
            const a = looks[p].regular.action;
            return a && a.label === words[`menu.new_${k}`] && a.plain && a.capsule && a.plus === ' d="M5 12h14", d="M12 5v14"';
        }) && !looks['/people'].regular.action,
        Object.fromEntries(SECTIONS.map((p) => [p, looks[p].regular.action])),
    );

    // From tab to tab nothing of the header moves, and each tab shows its own list, not the one before it.
    for (const path of ['/groups', '/people', '/events', '/photos']) {
        await go(path);
        await settled(path);
        await sleep(250);
        const before = await drawn();
        const tabs = await js(`[...document.querySelectorAll('[data-ui="page-tab"]')].map((a) => a.getAttribute('href')).filter((h) => h.startsWith('${path}') && !h.includes('?'))`);
        const moved = [], stale = [];
        for (const tab of tabs) {
            await js(`document.querySelector('[data-ui="page-tab"][href="${tab}"]').click()`);
            await settled(tab);
            await sleep(500);
            const now = await drawn();
            if (['width', 'header', 'row', 'icon', 'tabs', 'body'].some((k) => now[k] !== before[k])) moved.push({ tab, before, now });
            const page = await api('GET', `/layout/resolve?path=${encodeURIComponent(tab)}`, undefined, admin.token);
            const own = ((page.page ?? page).cells.find((c) => c.name === 'main').blocks.find((b) => Array.isArray(b.data?.items))?.data.items ?? []).map((i) => i.id);
            const shown = await js(`[...document.querySelectorAll('.layout-main :is([data-ui="group-card"], [data-ui="person"])')].map((e) => e.dataset.id)`);
            // The kinds whose cards name their item; a longer list may have its next page by now.
            if (['/groups', '/people'].includes(path) && shown.slice(0, own.length || undefined).join() !== own.join()) stale.push({ tab, own, shown });
        }
        check(S, `${path}: nothing of the header moves from tab to tab, and each tab shows its own list`, tabs.length > 1 && !moved.length && !stale.length, { tabs, moved, stale });
    }

    // From Yours to Featured, All is never what Featured shows, however long its list takes.
    await go('/groups?show=mine');
    await until(`document.querySelector('[data-ui="group-list"][data-show="mine"], [data-ui="list-empty"]')`, 8000);
    await js(`(() => {
        const was = window.fetch;
        window.__seen = new Set();
        window.fetch = async (...a) => { if (decodeURIComponent(String(a[0]?.url ?? a[0])).includes('/groups/featured')) await new Promise((r) => setTimeout(r, 700)); return was(...a); };
        const look = () => { window.__seen.add([location.pathname, document.querySelector('[data-ui="group-list"]')?.dataset.show ?? 'none', document.querySelectorAll('[data-ui="group-card"]').length].join()); window.__look = requestAnimationFrame(look); };
        look();
        document.querySelector('[data-ui="page-tab"][href="/groups/featured"]').click();
    })()`);
    await settled('/groups/featured');
    await sleep(1200);
    const steps = await js(`(cancelAnimationFrame(window.__look), [...window.__seen])`);
    const allCount = (await api('GET', '/groups?limit=100', undefined, admin.token)).items.length;
    check(S, 'from Yours to Featured, all the groups are never shown in between', !steps.some((x) => x.includes(',all,') && Number(x.split(',')[2]) === Math.min(allCount, 20)), { steps, allCount });

    // Search narrows the list in place where it was a box of the list's own, or a link.
    for (const path of ['/groups', '/people', '/events']) {
        await go(path);
        await settled(path);
        await js(`document.querySelector('[data-ui="page-header-search"]').click()`);
        await until(`document.activeElement?.dataset.ui === 'list-search-field'`, 4000);
        await send('Input.insertText', { text: 'zzqx' });
        const none = await until(`location.search === '?q=zzqx' && document.querySelector('[data-ui="list-empty"][data-searched]')`, 6000);
        const boxes = await js(`document.querySelectorAll('.layout-page input').length`);
        check(S, `${path}: Search narrows the list where it is, and it is the page’s one search field`, !!none && boxes === 1, { none: !!none, boxes });
    }

    // The app's own page, Notifications, has the same header.
    await go('/notifications');
    await until(`document.querySelector('[data-ui="notifications"] .page-head')`, 8000);
    await sleep(250);
    const own = await js(`(() => { const h = document.querySelector('[data-ui="notifications"] .page-head'), tall = (e) => Math.round(e.getBoundingClientRect().height); return { title: h.querySelector('h1')?.textContent, row: tall(h.querySelector('.page-head-row')), read: tall(h.querySelector('[data-ui="notifications-read-all"]')) }; })()`);
    check(S, 'Notifications has the same header, its buttons as tall', own.title === words['page.notifications'] && own.row === Number(first.row.split(',')[3]) && own.read === own.row, { own, row: first.row });

    // A guest's page is una-rs's HTML until the app takes it over: nothing of the header, the page or its cards moves then.
    const jar = (await send('Network.getAllCookies')).result.cookies;
    await send('Network.clearBrowserCookies');
    const guest = {}, origin = await js('location.origin');
    for (const path of SECTIONS) {
        const at = async (scripts) => {
            await send('Network.setBlockedURLs', { urls: scripts ? [] : ['*/assets/*.js'] });
            if (scripts) await go(path);
            else {
                await js('window.__old = true');
                await send('Page.navigate', { url: origin + path });
                await until(`!window.__old && document.readyState === 'complete' && document.querySelector('.page-head')`, 10000);
            }
            await sleep(400);
            return js(`(() => {
                const box = (e) => { const r = e.getBoundingClientRect(); return [r.left, r.top, r.width, r.height].map(Math.round).join(); };
                const of = (sel) => [...document.querySelectorAll(sel)].map(box);
                return { page: of('.layout-page').map((b) => b.split(',').slice(0, 3).join()), title: of('.page-head-icon, .page-head-title'), actions: of('.page-head-actions > *'), tabs: of('.page-head-tabs .u-tab'), cards: of('.layout-main :is(.card-grid, .profile-grid) > *').slice(0, 5) };
            })()`);
        };
        const [html, app] = [await at(false), await at(true)];
        const moved = Object.keys(html).filter((k) => JSON.stringify(html[k]) !== JSON.stringify(app[k]));
        if (moved.length || !html.title.length) guest[path] = Object.fromEntries(moved.map((k) => [k, { html: html[k], app: app[k] }]));
    }
    await send('Network.setBlockedURLs', { urls: [] });
    const places = {};
    for (const path of SECTIONS) {
        await go(path);
        places[path] = await until(`document.querySelector('[data-ui="page-header-search"]')?.tagName === 'BUTTON'`, 3000);
    }
    check(S, 'a guest searches every section in place too', SECTIONS.every((p) => places[p]), places);
    await go('/people?q=zzqx');
    check(S, 'a guest’s search that finds no one says so, with a way to clear it', !!(await until(`document.querySelector('[data-ui="list-empty"][data-searched] [data-ui="list-empty-clear"]')`, 6000)));
    await send('Network.clearBrowserCookies');
    await send('Network.setCookies', { cookies: jar });
    check(S, 'a guest’s page is drawn with its header, tabs and cards where the app puts them', !Object.keys(guest).length, guest);
    await viewport(1280, 800);
}
