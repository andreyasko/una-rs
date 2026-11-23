// Stage 4j's browser checks (docs/web-member-search.md, "Checks"), run by scripts/e2e.mjs with its tools (`t`);
// `E2E_ONLY=search` runs them alone. The member in the browser searches from the palette, reads everything found,
// each kind's tab a page at a time, follows a found item, meets a search too short and one that finds nothing, and
// keeps and clears recent searches; a guest searches the same words and finds only what guests may see. What is
// found is made through the API by the other member (organizations and a group) and the writer (posts, one for
// members only), with one word of this run's own in each.
//
// No accounts of its own (una-rs takes ten sign-ups an hour from one address, and the run is at that), and no
// sign-in: the browser's session is whoever the run left in it (the owner, in the whole run), named `me`. The
// guest's part clears the cookies and puts them back.

export async function searchChecks(t) {
    const { api, go, js, until, key, typeText, clickOn, check, ui, send, sleep, viewport, sent, words, focused, tag, alone, BASE, me, other, writer } = t;
    const s = 'search';
    const q = (selector) => `document.querySelector(${JSON.stringify(selector)})`;
    const count = (selector) => js(`document.querySelectorAll(${JSON.stringify(selector)}).length`);
    const textOf = (selector) => js(`${q(selector)}?.textContent.trim() ?? null`);
    const fill = (k, args = {}) => words[k].replace(/\{(\w+)\}/g, (_, a) => args[a] ?? `{${a}}`);
    const asked = (pattern, from = 0) => sent.slice(from).filter((r) => pattern.test(r.url));
    /** What the page asked una-rs for since `from`: its searches, not the frame's own. */
    const apiPaths = (from) =>
        sent
            .slice(from)
            .filter((r) => r.method === 'GET' && /\/api\/v1\/(search|groups)[/?]/.test(r.url))
            .map((r) => new URL(r.url).pathname.replace('/api/v1', '') + new URL(r.url).search);
    const where = () => js('location.pathname + location.search');
    const cookies = async () =>
        (await send('Network.getAllCookies')).result.cookies.map((c) => ({ name: c.name, value: c.value, domain: c.domain, path: c.path, secure: c.secure, httpOnly: c.httpOnly, ...(c.sameSite ? { sameSite: c.sameSite } : {}), ...(c.session ? {} : { expires: c.expires }) }));

    // ---------- What is found, through the API ----------
    const word = `kayak${tag}`;
    const meNow = await api('GET', '/me', undefined, me.token);
    const orgs = [];
    for (const n of [1, 2, 3, 4]) orgs.push(await api('POST', '/profiles', { kind: 'organization', display_name: `Harbour ${word} ${n}` }, other.token));
    const group = await api('POST', '/groups', { display_name: `Paddlers ${word}` }, other.token);
    // Each an activity whose object is the post, which search finds by the post's id.
    const posts = [];
    for (const n of [1, 2, 3]) posts.push((await api('POST', '/feed-posts', { body_html: `<p>Out on the water with the ${word} crew, day ${n}.</p>` }, writer.token)).object.id);
    const members = (await api('POST', '/feed-posts', { body_html: `<p>For members: the ${word} meeting point.</p>`, audience: 'members' }, writer.token)).object.id;
    const discovery = await api('GET', '/system/discovery');
    const modules = discovery.modules.map((m) => m.name);
    const CONTENT = { 'feed-posts': 'timeline', posts: 'posts', discussions: 'discussions', events: 'events', photos: 'photos', videos: 'videos', files: 'files', albums: 'albums' };
    const tabs = ['all', 'people', ...(modules.includes('groups') ? ['groups'] : []), ...Object.keys(CONTENT).filter((k) => modules.includes(CONTENT[k]))];

    // ---------- From the palette to the page ----------
    await viewport(1280, 800);
    await go('/');
    await js(`${ui('palette-open')}.focus()`);
    await key('Enter');
    await until(`document.activeElement?.matches('[data-ui="palette-input"]')`, 6000);
    await typeText(word);
    const entry = `go:/search?q=${word}`;
    const offered = await until(`${q(`[data-ui="palette-item"][data-value="${entry}"]`)} && ${q(`[data-ui="palette-item"][data-value="go:/groups/${group.id}"]`)}`, 8000);
    const label = await textOf(`[data-ui="palette-item"][data-value="${entry}"]`);
    check(s, 'the palette offers all results for the words, last, as people and groups come', offered && label === fill('web.palette.search_all', { query: word }) && (await js(`[...document.querySelectorAll('[data-ui="palette-item"]')].filter((e) => !e.hidden).at(-1)?.dataset.value`)) === entry, label);
    await key('ArrowUp');
    const highlighted = await js(`document.getElementById(document.activeElement.getAttribute('aria-activedescendant'))?.dataset.value ?? null`);
    check(s, 'Arrow Up from the field reaches it', highlighted === entry, highlighted);
    let mark = sent.length;
    await key('Enter');
    // The palette has closed (it animates out) before the page is used.
    const landed = await until(`location.pathname === '/search' && !${ui('palette')} && ${q('[data-ui="search-everything"]')} && !${q('[data-ui="search-everything"]')}.getAttribute('aria-busy')`, 10000);
    const at = await where();
    const title = await js('document.title');
    const field = await js(`[${ui('search-field')}?.value, document.activeElement?.tagName, document.querySelector('main h1')?.textContent]`);
    check(s, 'Enter goes to /search?q= with the words in the field; the tab is named by them, the heading takes focus', landed && at === `/search?q=${word}` && field[0] === word && field[1] === 'H1' && field[2] === words['page.search'] && title.includes(fill('web.search.title_for', { query: word })), { at, title, field });
    const everything = apiPaths(mark);
    check(s, 'everything is three requests: the best three people and groups, a page of content', everything.length === 3 && everything.includes(`/search/people?q=${word}&limit=3`) && everything.includes(`/groups?q=${word}&limit=3`) && everything.includes(`/search/content?q=${word}&limit=20`), everything);

    // ---------- Everything ----------
    const people = await js(`[...document.querySelectorAll('[data-ui="search-section"][data-kind="people"] [data-ui="person"]')].map((p) => p.dataset.id)`);
    const seeAll = await js(`${q('[data-ui="search-see-all"][data-kind="people"]')}?.getAttribute('href') ?? null`);
    check(s, 'people: three of the four found, with See all people', people.length === 3 && people.every((id) => orgs.some((o) => o.id === id)) && seeAll === `/search?q=${word}&kind=people`, { people, seeAll });
    const groupRows = await js(`[...document.querySelectorAll('[data-ui="search-section"][data-kind="groups"] [data-ui="group-card"]')].map((g) => g.dataset.id)`);
    check(s, 'groups: the group, as the groups list draws it, and no See all for one', groupRows.join() === group.id && !(await js(`!!${q('[data-ui="search-see-all"][data-kind="groups"]')}`)), groupRows);
    const hits = await js(`[...document.querySelectorAll('[data-ui="search-section"][data-kind="content"] [data-ui="search-hit"]')].map((h) => h.dataset.id)`);
    check(s, 'content: every post the member may see, the one for members too, newest first', hits.join() === [members, ...[...posts].reverse()].join(), hits);
    const marks = await js(`[...document.querySelectorAll('[data-ui="search-hit"] mark')].map((m) => m.textContent.toLowerCase())`);
    const kinds = await js(`[...document.querySelectorAll('[data-ui="search-hit"] .search-hit-kind')].map((k) => k.textContent)`);
    check(s, 'each row marks the words and says its kind', marks.length >= hits.length && marks.every((m) => m === word) && kinds.every((k) => k === words['web.kind.feed_post']), { marks, kinds });
    const status = await textOf('[data-ui="search-status"]');
    check(s, 'the polite status says the results are in', status === fill('web.search.found', { query: word }) && (await js(`${ui('search-status')}.getAttribute('aria-live')`)) === 'polite', status);
    const shownTabs = await js(`[...document.querySelectorAll('[data-ui="search-kinds"] a')].map((a) => a.dataset.kind)`);
    const current = await js(`${q('[data-ui="search-kinds"] a[aria-current="page"]')}?.dataset.kind ?? null`);
    check(s, 'a tab for each kind the site has, everything current', shownTabs.join() === tabs.join() && current === 'all', { shownTabs, tabs });

    // ---------- A kind's tab ----------
    mark = sent.length;
    await clickOn('[data-ui="search-see-all"][data-kind="people"]');
    const peopleTab = await until(`location.search.includes('kind=people') && document.querySelectorAll('[data-ui="search-kind"] [data-ui="person"]').length === 4`, 8000);
    const peopleAsked = apiPaths(mark);
    check(s, 'See all people is the People tab, its own address, one request a page', peopleTab && (await where()) === `/search?q=${word}&kind=people` && peopleAsked.join() === `/search/people?q=${word}&limit=20` && (await js(`${q('[data-ui="search-kinds"] a[aria-current="page"]')}?.dataset.kind`)) === 'people', peopleAsked);
    const follow = await js(`[...document.querySelectorAll('[data-ui="search-kind"] [data-ui="person"]')].map((p) => p.querySelector('[data-ui="row-action"]')?.dataset.action ?? null)`);
    check(s, 'each person row has what its row menu offers (Follow)', follow.length === 4 && follow.every((a) => a === 'graph.follow'), follow);
    await js('history.back()');
    const back = await until(`location.search === '?q=${word}' && document.querySelectorAll('[data-ui="search-section"][data-kind="content"] [data-ui="search-hit"]').length === 4`, 8000);
    check(s, 'Back is everything again', back, await where());

    // A kind of content, a page at a time: pages of two, as if there were many.
    const restore = alone('Fetch.requestPaused', (p) => {
        const url = new URL(p.request.url);
        if (url.pathname.endsWith('/search/content')) url.searchParams.set('limit', '2');
        void send('Fetch.continueRequest', { requestId: p.requestId, url: url.href });
    });
    await send('Fetch.enable', { patterns: [{ urlPattern: '*/api/v1/search/content*' }] });
    try {
        await clickOn('[data-ui="search-kinds"] a[data-kind="feed-posts"]');
        const two = await until(`location.search.includes('kind=feed-posts') && document.querySelectorAll('[data-ui="search-kind"] [data-ui="search-hit"]').length === 2 && ${ui('search-more')}`, 8000);
        const kindAsked = asked(/\/search\/content\?/, mark).at(-1)?.url ?? '';
        check(s, 'Posts asks for feed posts alone', two && new URL(kindAsked).searchParams.get('kind') === 'feed_post', kindAsked);
        await clickOn('[data-ui="search-more"]');
        const four = await until(`document.querySelectorAll('[data-ui="search-kind"] [data-ui="search-hit"]').length === 4 && !${ui('search-more')}`, 8000);
        const focus = await js(`document.activeElement?.closest('[data-ui="search-hit"]')?.dataset.id ?? null`);
        const ids = await js(`[...document.querySelectorAll('[data-ui="search-kind"] [data-ui="search-hit"]')].map((h) => h.dataset.id)`);
        check(s, 'Show more adds the next page, each once, focus on the first it added; at the end no button', four && new Set(ids).size === 4 && focus === ids[2], { ids, focus, at: await focused() });
    } finally {
        await send('Fetch.disable');
        restore();
    }
    const link = await js(`${q(`[data-ui="search-hit"][data-id="${posts[0]}"] a.search-hit-link`)}?.getAttribute('href')`);
    await clickOn(`[data-ui="search-hit"][data-id="${posts[0]}"] a.search-hit-link`);
    const opened = await until(`location.pathname === '/feed-posts/${posts[0]}' && document.querySelector('[data-ui="member-page"]')`, 8000);
    check(s, 'a found post leads to its page', link === `/feed-posts/${posts[0]}` && opened, { link, at: await where() });

    // ---------- Too short, and nothing found ----------
    await go(`/search?q=${word}`);
    await until(`${ui('search-everything')} && !${ui('search-everything')}.getAttribute('aria-busy')`, 8000);
    await js(`${ui('search-field')}.select()`);
    await typeText('k');
    mark = sent.length;
    await key('Enter');
    await sleep(300);
    const short = await js(`[${ui('search-short')}?.textContent, ${ui('search-short')}?.getAttribute('role'), ${ui('search-field')}.getAttribute('aria-describedby') === ${ui('search-short')}?.id, ${ui('search-field')}.value]`);
    check(s, 'one character asks nothing and says why, by the field, which keeps what was typed', short[0] === words['web.search.min'] && short[1] === 'alert' && short[2] && short[3] === 'k' && apiPaths(mark).length === 0 && (await where()) === `/search?q=${word}`, short);
    const nothing = `zz${tag}nothing`;
    await js(`${ui('search-field')}.select()`);
    await typeText(nothing);
    await key('Enter');
    const none = await until(`location.search === '?q=${nothing}' && ${q('[data-ui="search-none"]')}`, 8000);
    check(s, 'nothing found: said with what to try, no empty sections', none && (await textOf('[data-ui="search-none"] p')) === fill('web.search.none', { query: nothing }) && (await count('[data-ui="search-section"]')) === 0, await textOf('[data-ui="search-none"]'));

    // ---------- Recent searches ----------
    await go('/search');
    await until(`${ui('search-recent')}`, 6000);
    const kept = await js(`[...document.querySelectorAll('[data-ui="search-recent-item"] a')].map((a) => [a.textContent, a.getAttribute('href')])`);
    const stored = await js(`localStorage.getItem('una.search.recent.${meNow.account.id}')`);
    check(s, 'without words: this account’s recent searches, newest first, each a link to it again', kept[0]?.[0] === nothing && kept[1]?.[0] === word && kept[1]?.[1] === `/search?q=${word}` && JSON.parse(stored ?? '[]')[0] === nothing, { kept, stored });
    await clickOn('[data-ui="search-recent-item"] [data-ui="search-recent-remove"]');
    await sleep(150);
    const after = await js(`[...document.querySelectorAll('[data-ui="search-recent-item"] a')].map((a) => a.textContent)`);
    check(s, 'one removed: gone, said, and focus on the one that took its place', after[0] === word && !after.includes(nothing) && (await js(`document.activeElement?.textContent`)) === word, { after, focus: await focused() });
    await clickOn('[data-ui="search-recent-clear"]');
    await sleep(150);
    check(s, 'Clear all: none kept, the hint in their place, focus in the field', !(await js(`!!${ui('search-recent')}`)) && (await js(`!!${ui('search-hint')}`)) && (await js(`localStorage.getItem('una.search.recent.${meNow.account.id}')`)) === null && (await js(`document.activeElement === ${ui('search-field')}`)), await focused());

    // ---------- A phone ----------
    await viewport(390, 800);
    await go(`/search?q=${word}`);
    await until(`${ui('search-everything')} && !${ui('search-everything')}.getAttribute('aria-busy')`, 8000);
    const fit = await js(`[document.documentElement.scrollWidth, document.documentElement.clientWidth, ${ui('search-submit')}.getBoundingClientRect().right]`);
    check(s, 'on a phone the page fits: the kinds scroll in their row, the button beside the field', fit[0] <= fit[1] && fit[2] <= fit[1], fit);
    await viewport(1280, 800);

    // ---------- A guest ----------
    const jar = await cookies();
    // What the member's list holds now (the phone's search), which a guest's searches leave alone.
    await js(`localStorage.setItem('una.search.recent.${meNow.account.id}', JSON.stringify(['before the guest']))`);
    await send('Network.clearBrowserCookies');
    try {
        mark = sent.length;
        await go(`/search?q=${word}`);
        const guest = await until(`${ui('search-everything')} && !${ui('search-everything')}.getAttribute('aria-busy') && document.querySelector('[data-ui="search-hit"]')`, 10000);
        const guestHits = await js(`[...document.querySelectorAll('[data-ui="search-hit"]')].map((h) => h.dataset.id)`);
        const guestPeople = await count('[data-ui="search-section"][data-kind="people"] [data-ui="person"]');
        const actions = await count('[data-ui="row-actions"]');
        check(s, 'a guest searches too, and finds only what guests may see: no post for members, no actions on rows', guest && guestHits.join() === [...posts].reverse().join() && !guestHits.includes(members) && guestPeople === 3 && actions === 0, { guestHits, guestPeople, actions });
        const layout = asked(/\/layout\/resolve/, mark).length;
        check(s, 'the guests’ page is the search page itself, asking no layout', layout === 0, layout);
        const guestKept = await js(`[localStorage.getItem('una.search.recent'), localStorage.getItem('una.search.recent.${meNow.account.id}')]`);
        check(s, 'a guest’s recent searches are a guest’s, apart from the account’s', JSON.parse(guestKept[0] ?? '[]')[0] === word && guestKept[1] === JSON.stringify(['before the guest']), guestKept);
    } finally {
        if (jar.length) await send('Network.setCookies', { cookies: jar });
    }
    const page = await fetch(`${BASE}/search?q=${word}`);
    const other_ = await fetch(`${BASE}/people`);
    check(s, 'una-rs answers the search page with noindex, and no other page', page.headers.get('x-robots-tag') === 'noindex' && other_.headers.get('x-robots-tag') === null, page.headers.get('x-robots-tag'));
    await js(`localStorage.removeItem('una.search.recent'); localStorage.removeItem('una.search.recent.${meNow.account.id}')`);
    await go('/');
}
