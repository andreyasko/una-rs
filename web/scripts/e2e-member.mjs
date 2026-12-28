// The member app in the browser (docs/web-member.md): the gate, the feeds,
// paging, what arrives while a feed is read, Back, the item view and its
// states. Run by scripts/e2e.mjs with its helpers (`ctx`); `E2E_ONLY=member`
// runs this alone.
//
// The reader is the run's second member and the author its first, whom the
// reader follows (no accounts of its own: registrations from one address
// are limited by the hour, and the run is near the limit). The author's
// content is made through the API: feed posts enough for
// three pages, one with a poll, one with two pictures, an article, a
// discussion, an event, an album, a photo, a repost and a post in a group.

import { crc32, deflateSync } from 'node:zlib';

/** A PNG of one colour, `w` by `h`. */
export function png(w, h, rgb) {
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

export async function memberApp(ctx) {
    const { API, api, reader, author, js, until, go, key, clickOn, check, signInAs, clearSession, viewport, hold, shot, sent, sleep, ui, words, unbuilt } = ctx;
    const S = 'feeds';
    const count = (sel) => js(`document.querySelectorAll(${JSON.stringify(sel)}).length`);
    const text = (sel) => js(`document.querySelector(${JSON.stringify(sel)})?.textContent.trim() ?? null`);
    const asked = (pattern, from = 0) => sent.slice(from).filter((r) => pattern.test(r.url));
    const plural = (keyName, n) => {
        const m = words[keyName];
        const form = new RegExp(`${n === 1 ? 'one' : 'other'} \\{([^}]*)\\}`).exec(m);
        return form ? form[1].replace('#', String(n)) : m;
    };

    // ---------- Accounts and content ----------
    const authorProfile = (await api('GET', '/me', undefined, author.token)).active_profile_id;
    async function upload(name, rgb) {
        const form = new FormData();
        form.append('file', new Blob([png(320, 200, rgb)], { type: 'image/png' }), name);
        const res = await fetch(API + '/uploads', { method: 'POST', headers: { authorization: `Bearer ${author.token}` }, body: form });
        if (!res.ok) throw new Error(`upload: ${res.status}`);
        return (await res.json()).id;
    }
    const feedPost = (body, more = {}, by = author) => api('POST', '/feed-posts', { body_html: `<p>${body}</p>`, ...more }, by.token);
    for (let n = 1; n <= 24; n++) await feedPost(`Filler post ${n} of the member check`);
    const article = await api('POST', '/posts', { title: 'An <b>article</b> of the check', body_html: '<p>The article’s <strong>body</strong>.</p>', audience: 'public' }, author.token);
    const discussion = await api('POST', '/discussions', { title: 'A question of the check', body_html: '<p>What do you think?</p>' }, author.token);
    const event = await api('POST', '/events', { title: 'A meetup of the check', body_html: '<p>Come along.</p>', starts_at: '2027-01-15T18:00:00Z', timezone: 'UTC', location: 'The hall', online_url: 'https://meet.example/room', capacity: 25 }, author.token);
    // What a guest reads of a discussion: its poll, that it is resolved, and that a comment has a reply.
    const question = await api('POST', '/discussions', { title: 'A resolved question of the check', body_html: '<p>Which?</p>', audience: 'public', resolvable: true, poll: { question: 'Sea or hills?', options: ['Sea', 'Hills'] } }, author.token);
    const answer = await api('POST', `/content/${question.id}/comments`, { body: 'The sea, of course' }, author.token);
    await api('POST', `/content/${question.id}/comments`, { body: 'A reply under it', parent_id: answer.id }, author.token);
    await api('POST', `/discussions/${question.id}/resolution`, {}, author.token);
    const elsewhere = await api('POST', '/videos', { title: 'A video elsewhere', embed_url: 'https://video.example.test/watch?v=1' }, author.token);
    const draft = await api('POST', '/posts', { title: 'A draft of the check', body_html: '<p>Not yet.</p>', status: 'draft' }, reader.token);
    const album = await api('POST', '/albums', { title: 'An album of the check', media_ids: [await upload('album.png', [200, 80, 40])] }, author.token);
    const [photo] = await api('POST', '/photos', { media_ids: [await upload('photo.png', [40, 160, 90])], title: 'A photo of the check' }, author.token);
    const pictures = await feedPost('Two pictures of the check', { media_ids: [await upload('one.png', [40, 120, 200]), await upload('two.png', [200, 180, 40])] });
    const poll = await feedPost('A poll of the check', { poll: { question: 'Tea or coffee?', options: ['Tea', 'Coffee'] } });
    const members = await feedPost('For members of the check', { audience: 'members' });
    const group = await api('POST', '/groups', { display_name: 'Group of the check' }, author.token);
    const inGroup = await feedPost('Posted in the group of the check', { context_id: group.id });
    const seeded = (await api('GET', '/feeds/public?limit=100', undefined, author.token)).items.find((a) => a.actor?.handle?.startsWith('seed_'));
    const repost = seeded ? await api('POST', `/activities/${seeded.id}/repost`, undefined, author.token) : null;
    const own = await feedPost('The reader’s own post of the check', {}, reader);
    // The worker resizes the pictures and fans the posts out.
    for (let i = 0; i < 80; i++) {
        const a = await api('GET', `/feed-posts/${pictures.object.id}`, undefined, reader.token);
        if (a.object.media.length === 2 && a.object.media.every((m) => m.state === 'ready')) break;
        await sleep(250);
    }
    /** Waits until the worker has put `item` in the reader's home feed. */
    async function fannedOut(item) {
        for (let i = 0; i < 80; i++) {
            const home = await api('GET', '/feeds/home?limit=10', undefined, reader.token);
            if (home.items.some((a) => a.object.id === item)) return;
            await sleep(250);
        }
    }
    await fannedOut(inGroup.object.id);

    await clearSession();
    await viewport(1280, 800);

    // ---------- The gate ----------
    {
        const G = 'gate';
        const [first, second, third] = await unbuilt();
        await go(first);
        check(G, 'a guest keeps the guests’ page on a path outside the list', (await js(`!${ui('not-here-yet')}`)) && (await js(`!!document.querySelector('main')`)), await js(`document.title`));
        const gate = await js(`JSON.parse(document.getElementById('una-web')?.textContent ?? 'null')`);
        check(G, 'every page carries the list of the member app’s pages', Array.isArray(gate?.member_routes) && gate.member_routes.includes('/') && gate.member_routes.includes('/posts/{id}') && gate.neo_url === '', gate);
        await signInAs(reader);
        let mark = sent.length;
        await go(first);
        await until(ui('not-here-yet'));
        check(G, 'a member on a path outside the list is told it isn’t here yet', (await text(`[data-ui="not-here-yet"] h1`)) === words['web.not_here.title'], await text(`[data-ui="not-here-yet"] h1`));
        check(G, 'and nothing is asked of the layout for it by the app', asked(/\/api\/v1\/layout\/resolve/, mark).length === 0, asked(/\/api\/v1\/layout\/resolve/, mark).map((r) => r.url));
        check(G, 'the tab names it', (await js(`document.title`)).startsWith(words['web.not_here.title']), await js(`document.title`));
        for (const path of ['/no-such-page', '/no/such/page']) {
            await go(path);
            await until(ui('not-found'));
            check(G, `a member at ${path} is told there is no such page, not that it isn't here yet`, (await text('main h1')) === words['web.not_found.title'] && (await js(`!${ui('not-here-yet')}`)), await text('main h1'));
            const status = await js(`fetch(location.href).then((r) => r.status)`);
            check(G, `and una-rs answers ${path} 404`, status === 404, status);
        }
        // A page the layout has, about somebody or something that isn't there: a page this app answers, and one it doesn't.
        const nobodys = ['/people/999', '/people/999/followers', '/people/999/tabs/3', '/organizations/999', '/groups/999', '/groups/999/members', '/agents/999'];
        const said = [];
        for (const path of nobodys) {
            await go(path);
            await until(`document.querySelector('main [data-ui="not-found"], main [data-ui="member-page"], main [data-ui="not-here-yet"]')`);
            said.push([path, await text('main h1'), (await js(`document.title`)).split(' · ')[0], await js(`fetch(location.href).then((r) => r.status)`)]);
        }
        check(G, 'a member at the page of somebody or something that isn’t there is told so, as una-rs answers it: 404', said.every(([, h, title, status]) => h === words['web.not_found.title'] && title === h && status === 404), said);

        /** Follows a link to `path` in the page, as a script and at once. */
        const following = (path) => `(() => { const a = document.createElement('a'); a.href = ${JSON.stringify(path)}; document.body.append(a); a.click(); a.remove(); })()`;
        const follow = (path) => js(following(path));
        // Reached in the page too, where the layout's answer says so.
        await go(first);
        await until(ui('not-here-yet'));
        await follow('/agents/999');
        await until(ui('not-found'), 5000);
        check(G, 'and so is one who follows a link there from a page this app doesn’t answer', (await js('location.pathname')) === '/agents/999' && (await text('main h1')) === words['web.not_found.title'], await text('main h1'));

        // Moves between such addresses, each asked of the layout: only the last one's answer is drawn.
        await go(first);
        await until(ui('not-here-yet'));
        const late = await hold('GET', `*layout/resolve*${second.slice(1)}*`);
        await follow(second);
        const held = await late.paused;
        // Both before any answer: that there is no such page would load it from the server.
        await js(['/no-such-page', third].map(following).join(';'));
        const drawn = () => js(`(() => { const h = document.querySelector('main [data-ui="not-here-yet"] h1'); return { at: location.pathname, h: h?.textContent ?? null, focus: !!h && document.activeElement === h }; })()`);
        await until(`location.pathname === '${third}' && ${ui('not-here-yet')} && document.activeElement === document.querySelector('main h1')`, 4000);
        const before = await drawn();
        await late.release();
        await sleep(600);
        const after = await drawn();
        check(G, 'an answer for an address the member has left since changes nothing on the page they are on', held && [before, after].every((d) => d.at === third && d.h === words['web.not_here.title'] && d.focus), { held, before, after });

        // Nobody answers: that isn't a page the site has, nor one it lacks.
        await js(`window.__fetch = window.fetch; window.fetch = (what, how) => (String(what?.url ?? what).includes('/layout/resolve') ? Promise.reject(new TypeError('no network')) : window.__fetch(what, how))`);
        await follow('/no-such-page');
        await until(`${ui('member-failed')} || location.pathname === '/no-such-page' && !document.querySelector('main [aria-busy="true"]')`, 4000);
        await sleep(400);
        const failing = async () => ({ text: await text('main [data-ui="member-failed"] [role="alert"]'), here: await js(`!!${ui('not-here-yet')}`), h: await text('main h1'), title: await js(`document.title.split(' · ')[0]`), focus: await js(`document.activeElement === document.querySelector('main h1')`) });
        const failed = await failing();
        check(G, 'an address that can’t be asked about says why, not that its page is still to come', failed.text === words['web.problem.network'] && !failed.here, failed);
        check(G, 'and names itself: its heading and the tab say so, and focus is on the heading', failed.h === words['web.page.failed.title'] && failed.title === failed.h && failed.focus, failed);
        // Try again on it while it is being left for another address, whose answer is on its way.
        await js(`window.fetch = (what, how) => { const url = String(what?.url ?? what); if (!url.includes('/layout/resolve')) return window.__fetch(what, how); return url.includes('${second.slice(1)}') ? new Promise((r) => setTimeout(r, 200)).then(() => window.__fetch(what, how)) : Promise.reject(new TypeError('no network')); }`);
        const pressed = await js(`${following(second)}, (() => { const b = document.querySelector('main [data-ui="member-failed"] button'); b?.click(); return !!b; })()`);
        await until(ui('not-here-yet'), 3000);
        await sleep(400);
        const went = await drawn();
        check(G, 'Try again on a page being left asks for nothing: the one gone to is drawn', pressed && went.at === second && went.h === words['web.not_here.title'], { pressed, ...went, main: await text('main h1') });
        await follow('/no-such-page');
        await until(ui('member-failed'), 4000);
        await js(`window.fetch = window.__fetch`);
        if (failed.text) await clickOn('main [data-ui="member-failed"] button');
        await until(ui('not-found'), 5000);
        check(G, 'and Try again asks again', (await text('main h1')) === words['web.not_found.title'], await text('main h1'));

        // Beside what the address names, a block an admin set to something that isn't there (`from_path`), first in the page.
        const besides = async (kind, path, sel) => {
            await go(first);
            await until(ui('not-here-yet'));
            await js(`window.__fetch = window.fetch; window.fetch = async (what, how) => {
                const answer = await window.__fetch(what, how);
                if (!String(what?.url ?? what).includes('/layout/resolve')) return answer;
                const page = await answer.json();
                const like = page.cells.flatMap((c) => c.blocks).find((b) => b.from_path);
                page.cells.unshift({ name: 'side', blocks: [{ ...like, id: '1', kind: '${kind}', from_path: false, data: null, error: { status: 404, code: 'not_found' } }] });
                window.__beside = true;
                return new Response(JSON.stringify(page), { status: 200, headers: { 'content-type': 'application/json' } });
            }`);
            await follow(path);
            await until(`document.querySelector('main :is([data-ui="not-found"], [data-ui="item-gone"], ${sel})')`, 5000);
            return js(`({ beside: !!window.__beside, at: location.pathname, there: !!document.querySelector('main ${sel}'), h: document.querySelector('main h1')?.textContent ?? null })`);
        };
        const person = await besides('groups.view', `/people/${authorProfile}`, '[data-ui="profile-header"]');
        const item = await besides('events.view', `/videos/${elsewhere.id}`, '[data-ui="item-view"]');
        check(G, 'a person and an item that are there are shown, whatever an admin put beside them that isn’t', [person, item].every((p) => p.beside && p.there) && person.h?.includes(author.name), { person, item });

        // What wasn't there when it was opened, and is by the time the reader comes back to it.
        const soon = await api('POST', '/posts', { title: 'Published while the reader was away', body_html: '<p>Now.</p>', status: 'draft' }, author.token);
        await go(`/posts/${soon.id}`);
        await until(ui('not-found'));
        await follow(first);
        await until(ui('not-here-yet'));
        await api('PATCH', `/posts/${soon.id}`, { status: 'published' }, author.token);
        await js(`window.__not = 0; window.__see = new MutationObserver(() => { if (document.querySelector('main :is([data-ui="not-found"], [data-ui="item-gone"])')) window.__not++; }); window.__see.observe(document.querySelector('main'), { childList: true, subtree: true })`);
        await follow(`/posts/${soon.id}`);
        const came = await until(ui('item-view'), 5000);
        const not = await js(`window.__see.disconnect(), window.__not`);
        check(G, 'a page that had nothing there is asked for again, not drawn as not found first', came && not === 0, { came, not, h: await text('main h1') });
        // Not among what the feeds below count.
        await api('DELETE', `/posts/${soon.id}`, undefined, author.token);
        await go('/');
        await until(`${ui('feed')}`);
        await js(`window.__kept = true`);
        mark = sent.length;
        await follow(first);
        await until(ui('not-here-yet'));
        check(G, 'a link inside the app to such a path shows the same, with no page load', (await js(`window.__kept === true`)) && (await js(`location.pathname`)) === first && (await js(`!!${ui('not-here-yet')}`)), await js(`location.pathname`));
        // What the site says about itself, which the menus link to: opened, reloaded and followed inside the app.
        const about = ['about', 'terms', 'privacy'];
        const page = () => js(`({ at: location.pathname, h: document.querySelector('main h1')?.textContent.trim() ?? null, words: document.querySelector('main [data-ui="member-page"] .block-text')?.textContent.trim().length ?? 0, here: !!${ui('not-here-yet')}, kept: window.__kept === true })`);
        const drawn3 = (name) => until(`location.pathname === '/${name}' && document.querySelector('main [data-ui="member-page"] .block-text')`, 8000);
        const opened = [];
        for (const name of about) {
            for (const load of [() => go(`/${name}`), () => js(`location.reload()`)]) {
                await js(`window.__kept = true`);
                await load();
                await until(`window.__kept === undefined`, 8000);
                await drawn3(name);
                opened.push(await page());
            }
        }
        check(G, 'a member reads About, Terms and Privacy, opened and reloaded', opened.every((p, n) => p.at === `/${about[Math.floor(n / 2)]}` && p.h && p.words > 0 && !p.here && !p.kept), opened);
        await js(`window.__kept = true`);
        const followed = [];
        for (const name of about) {
            await follow(`/${name}`);
            await drawn3(name);
            followed.push(await page());
        }
        check(G, 'and by a link inside the app, with no page load', followed.every((p, n) => p.at === `/${about[n]}` && p.h && p.words > 0 && !p.here && p.kept), followed);
        await go('/studio');
        check(G, 'the app’s own pages aren’t gated', await js(`!${ui('not-here-yet')}`), await js(`document.querySelector('main h1')?.textContent`));
    }

    // ---------- The home feed ----------
    let mark = sent.length;
    await go('/');
    await until(`document.querySelectorAll('[data-ui="feed-card"]').length > 5`);
    {
        const home = `[data-ui="member-page"] .member-main [data-ui="feed"]`;
        check(S, 'a member’s home is the layout’s home with their feed (this run gives members the feed at /)', (await js(`document.querySelector('[data-ui="member-page"]')?.dataset.uri`)) === '/feed' && (await count(`${home} [data-ui="feed-card"]`)) > 5, await count(`${home} [data-ui="feed-card"]`));
        const api1 = asked(/\/api\/v1\/(layout\/resolve|feeds\/|activities\/|feed-posts\/|content\/|profiles\/|me$)/, mark).map((r) => r.url.replace(/^.*\/api\/v1/, ''));
        check(S, 'the shell carried the page: the first view asks for no page, no feed and no item', api1.length === 0, api1);
        check(S, 'the header names who is signed in, and the page is named Home', (await text(`.account-name`)) === reader.name && (await text(`[data-ui="member-home"] h1`)) === words['menu.home'] && (await js(`document.title`)).startsWith(words['menu.home']), await js(`document.title`));
        const kinds = await js(`[...document.querySelectorAll('${home} [data-ui="feed-card"]')].map((c) => c.dataset.kind)`);
        const need = ['feed_post', 'post', 'discussion', 'event', 'album', 'photo'];
        check(S, 'each kind of item has its card', need.every((k) => kinds.includes(k)), [...new Set(kinds)]);
        const chips = await js(`Object.fromEntries([...document.querySelectorAll('${home} [data-ui="feed-card"]')].map((c) => [c.dataset.kind, c.querySelector('[data-ui="kind"]')?.textContent.trim() ?? null]))`);
        check(S, 'a card names its kind in the catalog’s words, but a feed post', chips.post === words['web.kind.post'] && chips.event === words['web.kind.event'] && chips.feed_post === null, chips);
        const card = (item) => `${home} [data-ui="feed-card"][data-item="${item}"]`;
        check(S, 'a poll shows its question, its options and how many voted', (await text(`${card(poll.object.id)} .poll-question`)) === 'Tea or coffee?' && (await count(`${card(poll.object.id)} .poll-options li`)) === 2 && (await text(`${card(poll.object.id)} .poll-voters`))?.startsWith('No votes yet'), await text(`${card(poll.object.id)} [data-ui="poll"]`));
        check(S, 'pictures are a grid of links to the item', (await count(`${card(pictures.object.id)} .pictures a[href="/feed-posts/${pictures.object.id}"] img`)) === 2, await count(`${card(pictures.object.id)} .pictures img`));
        const loaded = await until(`[...document.querySelectorAll('${card(pictures.object.id)} .pictures img')].every((i) => i.complete && i.naturalWidth > 0)`, 8000);
        check(S, 'and they load', loaded, await js(`[...document.querySelectorAll('${card(pictures.object.id)} .pictures img')].map((i) => i.naturalWidth)`));
        check(S, 'an audience that isn’t everyone is said', (await text(`${card(members.object.id)} .audience`)) === words['form.audience.members'] && (await count(`${card(poll.object.id)} .audience`)) === 0, await text(`${card(members.object.id)} .audience`));
        if (repost) check(S, 'a repost says who reposted, over the item with its own author', (await text(`${home} [data-ui="feed-card"][data-id="${repost.id}"] [data-ui="reposted"]`))?.includes(author.name) && (await text(`${home} [data-ui="feed-card"][data-id="${repost.id}"] .author`)) === seeded.object.author.display_name, await text(`${home} [data-ui="feed-card"][data-id="${repost.id}"] [data-ui="reposted"]`));
        check(S, 'a title is text: markup in it isn’t markup', (await count(`${card(article.id)} .card-title b`)) === 0 && (await text(`${card(article.id)} .card-title`)) === 'An <b>article</b> of the check', await text(`${card(article.id)} .card-title`));
        check(S, 'the body is the sanitized rich text', (await count(`${card(poll.object.id)} .item-body p`)) === 1, await js(`document.querySelector('${card(poll.object.id)} .item-body')?.innerHTML`));
        check(S, 'each card is labelled by its author', await js(`[...document.querySelectorAll('${home} [data-ui="feed-card"]')].every((c) => document.getElementById(c.getAttribute('aria-labelledby'))?.textContent.trim())`), await js(`document.querySelector('${home} [data-ui="feed-card"]')?.getAttribute('aria-labelledby')`));
        check(S, 'the action row says what the API allows: the reader’s own post may be edited and deleted, another’s not', (await js(`(() => { const mine = document.querySelector('${card(own.object.id)} [data-ui="item-actions"]'); const theirs = document.querySelector('${card(poll.object.id)} [data-ui="item-actions"]'); return !!mine && 'canEdit' in mine.dataset && 'canDelete' in mine.dataset && !!theirs && !('canEdit' in theirs.dataset) && !('canDelete' in theirs.dataset); })()`)), await js(`JSON.stringify(document.querySelector('${card(own.object.id)} [data-ui="item-actions"]')?.dataset)`));
        const composer = await js(`(() => { const slot = document.querySelector('.member-main [data-ui="composer-slot"]'); const feed = document.querySelector('${home}'); return { slots: document.querySelectorAll('[data-ui="composer-slot"]').length, inFeed: !!feed?.querySelector('[data-ui="composer-slot"]'), above: !!slot && !!feed && !!(slot.compareDocumentPosition(feed) & Node.DOCUMENT_POSITION_FOLLOWING), closed: !!slot?.querySelector('[data-ui="compose-open"]') && !slot?.querySelector('[data-ui="compose-form"]') }; })()`);
        check(S, 'the composer is a block of its own above the feed, not part of it, closed to one line', composer.slots === 1 && !composer.inFeed && composer.above && composer.closed, composer);
        check(S, 'each card ends with its bar, showing what the API allows: every one may be reacted to', await js(`[...document.querySelectorAll('${home} [data-ui="feed-card"]')].every((c) => { const row = c.querySelector('[data-ui="item-actions"]'); return !!row && !row.hidden && ('canReact' in row.dataset) === !!row.querySelector('[data-ui="item-bar"] [data-ui="react"]'); })`), await count(`${home} [data-ui="item-bar"]`));
        await shot('member-home-1280');
    }

    // ---------- New items arrive behind "N new", from the stream ----------
    {
        const home = `[data-ui="member-page"] .member-main [data-ui="feed"]`;
        await until(`${ui('live')}?.textContent.trim() === ${JSON.stringify(words['web.live.live'])}`, 8000);
        await js(`window.scrollTo(0, 400)`);
        await sleep(200);
        const before = { cards: await count(`${home} [data-ui="feed-card"]`), y: await js(`scrollY`), top: await js(`document.querySelector('${home} [data-ui="feed-card"]').dataset.id`), at: await js(`document.querySelectorAll('${home} [data-ui="feed-card"]')[3].getBoundingClientRect().top`) };
        mark = sent.length;
        const first = await feedPost('Arrived while reading, the first');
        const got1 = await until(`${ui('feed-new')}`, 10000);
        check(S, 'a post made while the feed is read waits behind a button at its top', got1 && (await text(`[data-ui="feed-new"]`)) === plural('web.feed.new', 1), await text(`[data-ui="feed-new"]`));
        const second = await feedPost('Arrived while reading, the second');
        const got2 = await until(`${ui('feed-new')}?.textContent.trim() === ${JSON.stringify(plural('web.feed.new', 2))}`, 10000);
        check(S, 'and the next one is counted with it', got2, await text(`[data-ui="feed-new"]`));
        check(S, 'nothing being read moved: the same cards, the same scroll', (await count(`${home} [data-ui="feed-card"]`)) === before.cards && (await js(`scrollY`)) === before.y && (await js(`document.querySelector('${home} [data-ui="feed-card"]').dataset.id`)) === before.top && (await js(`document.querySelectorAll('${home} [data-ui="feed-card"]')[3].getBoundingClientRect().top`)) === before.at, { before, cards: await count(`${home} [data-ui="feed-card"]`), y: await js(`scrollY`), top: await js(`document.querySelector('${home} [data-ui="feed-card"]').dataset.id`), at: await js(`document.querySelectorAll('${home} [data-ui="feed-card"]')[3].getBoundingClientRect().top`) });
        check(S, 'it is said in a polite live region', (await js(`(() => { const s = document.querySelector('${home} [data-ui="feed-status"]'); return s.getAttribute('aria-live') === 'polite' && s.textContent.trim(); })()`)) === plural('web.feed.new', 2), await text(`${home} [data-ui="feed-status"]`));
        check(S, 'they came by the socket: no feed and no sync was asked for', asked(/\/api\/v1\/(feeds|sync|layout)/, mark).length === 0, asked(/\/api\/v1\/(feeds|sync|layout)/, mark).map((r) => r.url));
        // Under the top bar where there is one; with the sidebar (members' default) the window's top is the bar's place.
        check(S, 'the button stays in view under the bar while the reader is further down', await js(`(() => { const r = document.querySelector('[data-ui="feed-new"]').getBoundingClientRect(); const bar = document.querySelector('header.bar'); return r.top >= (bar ? bar.getBoundingClientRect().bottom : 0) && r.bottom < innerHeight; })()`), await js(`document.querySelector('[data-ui="feed-new"]').getBoundingClientRect().top`));
        await js(`document.querySelector('[data-ui="feed-new"]').focus()`);
        await key('Enter');
        await until(`!${ui('feed-new')}`);
        const top = await js(`[...document.querySelectorAll('${home} [data-ui="feed-card"]')].slice(0, 2).map((c) => c.dataset.id)`);
        check(S, 'pressed, they are shown at the top, newest first', (await count(`${home} [data-ui="feed-card"]`)) === before.cards + 2 && top[0] === second.id && top[1] === first.id, top);
        const focusedNew = await until(`document.activeElement?.dataset.id === ${JSON.stringify(second.id)}`, 2000);
        check(S, 'and focus is on the first of them', focusedNew, await js(`document.activeElement?.dataset.ui + ':' + document.activeElement?.dataset.id`));
        check(S, 'which the live region says', (await text(`${home} [data-ui="feed-status"]`)) === plural('web.feed.shown', 2), await text(`${home} [data-ui="feed-status"]`));

        // A tombstone: the author deletes one; it leaves the list by itself.
        mark = sent.length;
        await api('DELETE', `/feed-posts/${first.object.id}`, undefined, author.token);
        const went = await until(`!document.querySelector('${home} [data-ui="feed-card"][data-id="${first.id}"]')`, 10000);
        check(S, 'an item deleted while the feed is open leaves it, by the stream’s tombstone', went && asked(/\/api\/v1\/(feeds|sync|layout)/, mark).length === 0, await count(`${home} [data-ui="feed-card"]`));
    }

    // ---------- The public feed: older pages ----------
    const updates = `[data-ui="feed"][data-feed="timeline.public"]`;
    {
        mark = sent.length;
        await go('/updates');
        await until(`document.querySelectorAll('${updates} [data-ui="feed-card"]').length === 20`);
        check(S, 'the public feed shows its first page of twenty', (await count(`${updates} [data-ui="feed-card"]`)) === 20, await count(`${updates} [data-ui="feed-card"]`));
        check(S, 'a page of twenty is no request for any item', asked(/\/api\/v1\/(activities|feed-posts|posts|content|profiles)\//, mark).length === 0, asked(/\/api\/v1\/(activities|feed-posts|posts|content|profiles)\//, mark).map((r) => r.url));
        check(S, 'the page has a heading, for the title and for focus', (await js(`document.querySelectorAll('main h1').length`)) === 1 && (await js(`document.title`)).length > 0, await text('main h1'));
        check(S, 'there is a real control for older posts', (await text(`${updates} [data-ui="feed-older"]`)) === words['web.feed.older'] && (await js(`document.querySelector('${updates} [data-ui="feed-older"]').tagName`)) === 'BUTTON', await text(`${updates} [data-ui="feed-older"]`));
        mark = sent.length;
        await js(`document.querySelector('${updates} [data-ui="feed-older"]').focus({ preventScroll: true })`);
        await key('Enter');
        await until(`document.querySelectorAll('${updates} [data-ui="feed-card"]').length === 40`, 8000);
        const older = asked(/\/api\/v1\/feeds\/public\?/, mark).map((r) => r.url);
        check(S, 'Enter on it loads the next page by the block’s endpoint and its cursor, once', (await count(`${updates} [data-ui="feed-card"]`)) === 40 && older.length === 1 && /limit=20/.test(older[0]) && /[?&]cursor=/.test(older[0]), older);
        const focusedOlder = await until(`document.activeElement === document.querySelectorAll('${updates} [data-ui="feed-card"]')[20]`, 2000);
        check(S, 'focus follows to the first of the older posts', focusedOlder, await js(`document.activeElement?.dataset.ui`));
        check(S, 'and the live region says how many came', (await text(`${updates} [data-ui="feed-status"]`)) === plural('web.feed.loaded', 20), await text(`${updates} [data-ui="feed-status"]`));
        check(S, 'no activity is shown twice', await js(`(() => { const ids = [...document.querySelectorAll('${updates} [data-ui="feed-card"]')].map((c) => c.dataset.id); return new Set(ids).size === ids.length; })()`), await count(`${updates} [data-ui="feed-card"]`));
        mark = sent.length;
        await js(`window.scrollTo(0, document.documentElement.scrollHeight)`);
        const more = await until(`document.querySelectorAll('${updates} [data-ui="feed-card"]').length > 40`, 8000);
        check(S, 'scrolling near the end loads the next page by itself', more && asked(/\/api\/v1\/feeds\/public\?.*cursor=/, mark).length >= 1, await count(`${updates} [data-ui="feed-card"]`));
        // To the end: the control gives way to the feed's last words.
        for (let i = 0; i < 12 && (await js(`!!${ui('feed-older')}`)); i++) {
            await js(`window.scrollTo(0, document.documentElement.scrollHeight)`);
            await sleep(400);
        }
        check(S, 'at the end the control is gone and the feed says so', (await js(`!${ui('feed-older')}`)) && (await text(`${updates} [data-ui="feed-end"]`)) === words['web.feed.end'], await text(`${updates} .feed-more`));
    }

    // ---------- Back keeps the feed and the place ----------
    {
        const cards = await count(`${updates} [data-ui="feed-card"]`);
        const target = await js(`(() => { const c = document.querySelectorAll('${updates} [data-ui="feed-card"]')[30]; c.querySelector('a.when').scrollIntoView({ block: 'center' }); return c.dataset.id; })()`);
        await sleep(300);
        const y = await js(`scrollY`);
        const offset = await js(`document.querySelector('${updates} [data-ui="feed-card"][data-id="${target}"]').getBoundingClientRect().top`);
        await clickOn(`${updates} [data-ui="feed-card"][data-id="${target}"] a.when`);
        await until(`${ui('item-view')}?.dataset.whole !== undefined`, 8000);
        check(S, 'a card’s time leads to the item, at the top of its page', (await js(`scrollY`)) === 0 && /^\/[a-z-]+\/\d+$/.test(await js(`location.pathname`)), await js(`location.pathname`));
        mark = sent.length;
        await js(`history.back()`);
        await until(`document.querySelectorAll('${updates} [data-ui="feed-card"]').length === ${cards}`, 5000);
        await sleep(400);
        const back = { cards: await count(`${updates} [data-ui="feed-card"]`), y: await js(`scrollY`), offset: await js(`document.querySelector('${updates} [data-ui="feed-card"][data-id="${target}"]')?.getBoundingClientRect().top`) };
        check(S, 'Back shows the feed as it was left, every page of it', back.cards === cards, back);
        check(S, 'at the post the reader left from', Math.abs(back.y - y) <= 2 && Math.abs(back.offset - offset) <= 2, { was: { y, offset }, back });
        check(S, 'with nothing asked for again', asked(/\/api\/v1\/(feeds|layout)/, mark).length === 0, asked(/\/api\/v1\/(feeds|layout)/, mark).map((r) => r.url));
        await js(`history.forward()`);
        await until(ui('item-view'));
        await js(`history.back()`);
        await until(`document.querySelectorAll('${updates} [data-ui="feed-card"]').length === ${cards}`, 5000);
        await sleep(400);
        check(S, 'and again after Forward and Back', Math.abs((await js(`scrollY`)) - y) <= 2, await js(`scrollY`));
    }

    // ---------- A profile's feed and a group's ----------
    {
        await go(`/people/${authorProfile}`);
        const feed = `[data-ui="feed"][data-feed="timeline.profile"]`;
        await until(`document.querySelectorAll('${feed} [data-ui="feed-card"]').length > 5`);
        check(S, 'a profile’s page has its header and its timeline', (await text('main h1')) === author.name && (await count(`${feed} [data-ui="feed-card"]`)) === 20 && (await js(`[...document.querySelectorAll('${feed} [data-ui="feed-card"]')].every((c) => c.textContent.includes('${author.name}'))`)), await count(`${feed} [data-ui="feed-card"]`));
        mark = sent.length;
        await js(`document.querySelector('${feed} [data-ui="feed-older"]').focus({ preventScroll: true })`);
        await key('Enter');
        await until(`document.querySelectorAll('${feed} [data-ui="feed-card"]').length > 20`, 8000);
        check(S, 'and pages by its own endpoint', asked(new RegExp(`/api/v1/profiles/${authorProfile}/timeline\\?.*cursor=`), mark).length === 1, asked(/timeline/, mark).map((r) => r.url));
        // `go()` reloaded the page; wait for the realtime socket's initial sync
        // frame before posting so the live hint isn't sent before `hello`.
        await until(`performance.getEntriesByName('una-realtime-live').length > 0`, 10000);
        const fresh = await feedPost('Arrived on the profile');
        const got = await until(`${ui('feed-new')}`, 10000);
        check(S, 'a post by someone the reader follows arrives on their profile’s timeline too', got, await text(`[data-ui="feed-new"]`));
        await api('DELETE', `/feed-posts/${fresh.object.id}`, undefined, author.token);
        await until(`!${ui('feed-new')}`, 10000);
        check(S, 'and deleted before it was shown, it stops waiting', await js(`!${ui('feed-new')}`), await text(`[data-ui="feed-new"]`));
        await go(`/groups/${group.id}`);
        await until(`document.querySelector('${feed} [data-ui="feed-card"]')`);
        check(S, 'a group’s page has its header and what was posted in it', (await text('main h1')) === 'Group of the check' && (await count(`${feed} [data-ui="feed-card"][data-item="${inGroup.object.id}"]`)) === 1, await count(`${feed} [data-ui="feed-card"]`));
        check(S, 'a feed at its end shows no control for older posts', await js(`!${ui('feed-older')}`), await text(`${feed} .feed-more`));
    }

    // ---------- The item view ----------
    const I = 'item';
    {
        await go('/');
        const home = `[data-ui="member-page"] .member-main [data-ui="feed"]`;
        await until(`document.querySelector('${home} [data-ui="feed-card"][data-item="${pictures.object.id}"]')`);
        // The item's own requests, since Home's may be asked again behind it, and every one of them: a press asks for the page
        // early (member/ahead.ts), and the page opening may ask for itself beside it.
        const held = await hold('GET', `*layout/resolve*${pictures.object.id}*`, 8000, { every: true });
        await clickOn(`${home} [data-ui="feed-card"][data-item="${pictures.object.id}"] a.when`);
        const paused = await held.paused;
        await sleep(150);
        const pending = await js(`(() => { const v = ${ui('item-view')}; return v ? { busy: v.getAttribute('aria-busy'), text: v.querySelector('.item-body')?.textContent.trim(), imgs: v.querySelectorAll('.pictures img').length, who: v.querySelector('.author')?.textContent.trim() } : null; })()`);
        check(I, 'while the item loads, what the feed held of it is shown: never a blank frame', paused && pending?.busy === 'true' && pending.text === 'Two pictures of the check' && pending.imgs === 2 && pending.who === author.name, pending);
        await held.release();
        await until(`${ui('item-view')}?.dataset.whole !== undefined`, 8000);
        check(I, 'then the whole item, in the same place', (await js(`${ui('item-view')}.getAttribute('aria-busy')`)) === null && (await count(`[data-ui="item-view"]`)) === 1, await js(`${ui('item-view')}.dataset.id`));
        check(I, 'the tab and the heading name a feed post by its first words', (await js(`document.title`)).startsWith('Two pictures of the check') && (await text('main h1')) === 'Two pictures of the check', await js(`document.title`));
        check(I, 'its comments have their place under it', (await count(`#comments [data-ui="item-comments"][data-item="${pictures.object.id}"]`)) === 1, await count(`[data-ui="item-comments"]`));
        check(I, 'the action row is there for the page, saying what the API allows', await js(`(() => { const r = document.querySelector('[data-ui="item-view"] [data-ui="item-actions"]'); return !!r && r.dataset.where === 'page' && !('canEdit' in r.dataset) && 'canReact' in r.dataset; })()`), await js(`JSON.stringify(document.querySelector('[data-ui="item-view"] [data-ui="item-actions"]')?.dataset)`));

        // The media viewer, by keyboard.
        await js(`document.querySelector('[data-ui="item-view"] [data-ui="media-open"]').focus()`);
        await key('Enter');
        const opened = await until(`${ui('media-viewer')}?.open`, 8000);
        check(I, 'Enter on a picture opens the viewer, a modal dialog with focus inside', opened && (await js(`${ui('media-viewer')}.matches(':modal') && ${ui('media-viewer')}.contains(document.activeElement)`)), await js(`document.activeElement?.dataset.ui`));
        check(I, 'it says which picture of how many', (await text(`[data-ui="viewer-where"]`)) === 'Picture 1 of 2', await text(`[data-ui="viewer-where"]`));
        await key('ArrowRight');
        check(I, 'ArrowRight shows the next', (await text(`[data-ui="viewer-where"]`)) === 'Picture 2 of 2', await text(`[data-ui="viewer-where"]`));
        await key('ArrowRight');
        check(I, 'and wraps', (await text(`[data-ui="viewer-where"]`)) === 'Picture 1 of 2', await text(`[data-ui="viewer-where"]`));
        for (let i = 0; i < 6; i++) await key('Tab');
        check(I, 'Tab stays inside it', await js(`${ui('media-viewer')}.contains(document.activeElement)`), await js(`document.activeElement?.tagName`));
        await shot('member-viewer-1280');
        await key('Escape');
        await until(`!${ui('media-viewer')}`);
        check(I, 'Escape closes it and gives focus back to the picture', (await js(`!${ui('media-viewer')}`)) && (await js(`document.activeElement?.dataset.ui`)) === 'media-open', await js(`document.activeElement?.dataset.ui`));

        // Each kind's own page.
        const pages = [
            [`/posts/${article.id}`, 'post', 'An <b>article</b> of the check'],
            [`/discussions/${discussion.id}`, 'discussion', 'A question of the check'],
            [`/events/${event.id}`, 'event', 'A meetup of the check'],
            [`/albums/${album.id}`, 'album', 'An album of the check'],
            [`/photos/${photo.id}`, 'photo', 'A photo of the check'],
        ];
        for (const [path, kind, title] of pages) {
            await go(path);
            await until(`${ui('item-view')}`, 8000);
            const seen = await js(`(() => { const v = ${ui('item-view')}; return v ? { kind: v.dataset.kind, h1: (v.querySelector('h1') ?? document.querySelector('.page-head[data-subject] h1'))?.textContent, who: v.querySelector('.author')?.textContent.trim(), chip: v.querySelector('[data-ui="kind"]')?.textContent.trim(), markup: v.querySelectorAll('h1 b').length } : null; })()`);
            check(I, `${kind}: its page shows it, by its title and its author`, seen?.kind === kind && seen.h1 === title && seen.who === author.name && seen.chip === words[`web.kind.${kind}`] && seen.markup === 0, seen);
        }
        await go(`/events/${event.id}`);
        await until(ui('event-facts'));
        check(I, 'an event says when and where', (await text(`[data-ui="event-facts"]`))?.includes('The hall') && (await js(`document.querySelector('[data-ui="event-facts"] time')?.getAttribute('datetime')`))?.startsWith('2027-01-15T18:00'), await text(`[data-ui="event-facts"]`));
        const online = await js(`(() => { const a = document.querySelector('[data-ui="event-facts"] a'); return a && { href: a.href, target: a.target, rel: a.rel, facts: document.querySelector('[data-ui="event-facts"]').textContent }; })()`);
        check(I, 'and how to join it online, as a link out, and how many can go', online?.href === 'https://meet.example/room' && online.target === '_blank' && /noopener/.test(online.rel) && online.facts.includes(words['form.events.capacity'] + '25'), online ?? (await text(`[data-ui="event-facts"]`)));
        await shot('member-event-1280');
        await go(`/videos/${elsewhere.id}`);
        await until(ui('item-view'));
        const watch = await js(`(() => { const a = document.querySelector('[data-ui="item-view"] [data-ui="embed-link"]'); return a && { href: a.href, target: a.target, rel: a.rel }; })()`);
        check(I, 'a video on another site is a link to it', watch?.href === 'https://video.example.test/watch?v=1' && watch.target === '_blank' && /noopener/.test(watch.rel), watch);
        // The length of a video lies in its corner (the check has no video of its own to play: the badge is put on the page).
        const badge = await js(`(() => { const v = document.createElement('div'); v.className = 'media-list'; v.innerHTML = '<div class="u-media-well video-well"><span class="u-duration-badge">0:03</span></div>'; document.querySelector('[data-ui="item-view"]').append(v); const b = v.querySelector('.u-duration-badge').getBoundingClientRect(); const w = v.querySelector('.video-well').getBoundingClientRect(); v.remove(); return { height: b.height, top: b.top - w.top }; })()`);
        check(I, 'a video’s length is a small badge in its corner, over none of the player', badge.height > 0 && badge.height <= 32 && badge.top >= 0 && badge.top <= 12, badge);
        await go(`/posts/${draft.id}`);
        await until(ui('item-view'));
        check(I, 'a draft says on its page that it is one', (await js(`[...document.querySelectorAll('[data-ui="item-view"] .card-notes .chip')].map((c) => c.textContent)`)).join() === [words['web.kind.post'], words['web.item.draft']].join(), await text(`[data-ui="item-view"] .card-notes`));
        await go(`/posts/${article.id}`);
        await until(ui('item-view'));
        check(I, 'an article’s body is its sanitized rich text', (await js(`document.querySelector('[data-ui="item-view"] .item-body strong')?.textContent`)) === 'body', await js(`document.querySelector('[data-ui="item-view"] .item-body')?.innerHTML`));
        await go(`/feed-posts/${own.object.id}`);
        await until(ui('item-view'));
        check(I, 'the reader’s own item says it may be edited and deleted', await js(`(() => { const r = document.querySelector('[data-ui="item-view"] [data-ui="item-actions"]'); return 'canEdit' in r.dataset && 'canDelete' in r.dataset; })()`), await js(`JSON.stringify(document.querySelector('[data-ui="item-view"] [data-ui="item-actions"]')?.dataset)`));
        await clickOn(`[data-ui="item-view"] [data-ui="menu-trigger"]`);
        await until(ui('menu-item'), 4000);
        await clickOn(`[data-ui="menu-item"][data-value="edit"]`);
        await until(ui('editor-text'), 8000);
        const box = await js(`(() => { const e = ${ui('editor-text')}; const f = e?.closest('form'); return e && f && { box: e.getBoundingClientRect().width, form: f.getBoundingClientRect().width }; })()`);
        check(I, 'edited where it stands, its text box is as wide as its form', box && box.form > 600 && box.form - box.box <= 2, box);
        await go(`/feed-posts/${members.object.id}`);
        await until(ui('item-view'));
        check(I, 'who may see it is said on its page', (await text(`[data-ui="item-view"] .audience`)) === words['form.audience.members'], await text(`[data-ui="item-view"] .audience`));
        await api('POST', `/content/${poll.object.id}/comments`, { body: 'A comment of the check' }, author.token);
        await go(`/feed-posts/${poll.object.id}`);
        await until(ui('item-view'));
        const said = () => js(`document.querySelector('[data-ui="item-view"] [data-ui="comments-link"]')?.getAttribute('aria-label')`);
        check(I, 'the bar counts its comments, named in words, once, and the comments are under it in their thread', (await said()) === plural('web.social.comments', 1) && (await count(`[data-ui="item-view"] [data-count="comments"]`)) === 0 && (await until(`document.querySelector('#comments [data-ui="thread"]')?.textContent.includes('A comment of the check')`, 8000)), await text(`[data-ui="item-view"] [data-ui="item-bar"]`));
        await shot('member-item-1280');

        // The bar's count follows the thread, without a reload: another's comment and its deletion arriving by the
        // stream on a page that holds the item's activity, and the reader's own on each kind's page.
        const counts = (n) => until(`document.querySelector('[data-ui="item-view"] [data-ui="comments-link"]')?.getAttribute('aria-label') === ${JSON.stringify(plural('web.social.comments', n))}`, 10000);
        await js(`window.e2eNoReload = true`);
        const another = await api('POST', `/content/${poll.object.id}/comments`, { body: 'Another comment of the check' }, author.token);
        check(I, 'another’s comment arriving by the stream: the bar counts one more, without a reload', (await counts(2)) && (await js(`window.e2eNoReload === true`)), await said());
        await api('DELETE', `/comments/${another.id}`, undefined, author.token);
        check(I, 'and one less when it is deleted', (await counts(1)) && (await js(`window.e2eNoReload === true`)), await said());
        for (const [path, kind, id] of [[`/posts/${article.id}`, 'post', article.id], [`/discussions/${discussion.id}`, 'discussion', discussion.id], [`/events/${event.id}`, 'event', event.id]]) {
            await go(path);
            await until(`document.querySelector('[data-ui="comment-box"] textarea') && document.querySelector('[data-ui="item-view"] [data-ui="comments-link"]')`, 8000);
            // An event's comments are a tab of its page, which its bar's button opens, as links to a comment do.
            if (kind === 'event') {
                const away = await js(`!document.querySelector('#comments')?.offsetParent`);
                await viewport(1280, 420); // short, so the button is under the first screen
                await js(`document.querySelector('[data-ui="item-view"] [data-ui="comments-link"]').scrollIntoView({ block: 'center' })`);
                await sleep(300);
                await clickOn('[data-ui="item-view"] [data-ui="comments-link"]');
                await until(`!!document.querySelector('#comments')?.offsetParent`, 6000);
                await sleep(200);
                const byButton = await js(`document.querySelector('[data-ui="event-sections"] [aria-current]')?.dataset.section`);
                const put = await js(`({ y: scrollY, top: Math.round(document.querySelector('#comments').getBoundingClientRect().top), focus: document.activeElement?.id })`);
                check(I, 'the button shows them from their start, with focus', put.top > 0 && put.top < 400 && put.focus === 'comments', put);
                await viewport(1280, 800);
                await go(`${path}/attendees`); // another address: the same one but for its fragment isn't loaded again
                await go(`${path}#comment-1`);
                await until(`!!document.querySelector('#comments')?.offsetParent`, 8000);
                check(I, 'an event’s comments are its Comments tab, opened by the button that counts them and by a comment’s address', away && byButton === 'comments' && (await js(`document.querySelector('[data-ui="event-sections"] [aria-current]')?.dataset.section`)) === 'comments', { away, byButton });
            }
            const before = (await api('GET', `/content/${id}/social`, undefined, reader.token)).stats.comments;
            await js(`window.e2eNoReload = true`);
            const body = `The reader’s comment on the ${kind}`;
            await js(`document.querySelector('[data-ui="comment-box"] textarea').value = ${JSON.stringify(body)}`);
            await js(`document.querySelector('[data-ui="comment-box"]').requestSubmit()`);
            check(I, `${kind}: commenting, the bar counts one more, without a reload`, (await counts(before + 1)) && (await js(`window.e2eNoReload === true`)), await said());
            const mine = (await api('GET', `/content/${id}/comments`, undefined, reader.token)).items.find((c) => c.body === body);
            await clickOn(`#comment-${mine.id} [data-ui="menu-trigger"]`);
            await until(`document.querySelector('[data-ui="menu-item"][data-value="delete"]')`, 4000);
            await clickOn('[data-ui="menu-item"][data-value="delete"]');
            await until(ui('delete-confirm'), 6000);
            await clickOn('[data-ui="delete-confirm"]');
            check(I, `${kind}: deleting it, one less`, (await counts(before)) && (await js(`window.e2eNoReload === true`)), await said());
        }

        // What isn't there.
        await go('/feed-posts/1');
        await until(ui('not-found'));
        check(I, 'an item that never was is the not-found page', (await js(`!!${ui('not-found')} && !${ui('item-gone')}`)) && (await text('main h1')) === words['web.not_found.title'], await text('main h1'));
        const hidden = await feedPost('Only for the author of the check', { audience: 'private' });
        await go(`/feed-posts/${hidden.object.id}`);
        await until(ui('not-found'));
        check(I, 'one that isn’t this viewer’s to see is the same page, and shows nothing of it', (await js(`!!${ui('not-found')}`)) && !(await js(`document.body.innerText`)).includes('Only for the author'), await text('main h1'));

        await go('/photos/1/edit');
        await until(`${ui('not-found')} || ${ui('member-page')}`);
        check(I, 'nor is the edit page of one that isn’t there: the same page, never a heading alone', (await js(`!!${ui('not-found')}`)) && (await text('main h1')) === words['web.not_found.title'], await text('main'));
        await go(`/posts/${article.id}/edit`);
        await until(`document.querySelector('main')?.textContent.includes(${JSON.stringify(words['problem.forbidden'])})`);
        check(I, 'and one the reader may read but not edit says so', (await text('main')).includes(words['problem.forbidden']) && (await js(`!${ui('not-found')}`)), await text('main'));

        // Gone while it is open, and gone when the reader comes back to it.
        const doomed = await feedPost('Soon gone, of the check');
        await fannedOut(doomed.object.id);
        await go('/');
        await until(`document.querySelector('${home} [data-ui="feed-card"][data-item="${doomed.object.id}"]')`, 8000);
        await clickOn(`${home} [data-ui="feed-card"][data-item="${doomed.object.id}"] a.when`);
        await until(`${ui('item-view')}?.dataset.whole !== undefined`, 8000);
        mark = sent.length;
        await api('DELETE', `/feed-posts/${doomed.object.id}`, undefined, author.token);
        const gone = await until(ui('item-gone'), 10000);
        check(I, 'an item deleted while its page is open becomes “no longer available”, by the stream', gone && (await text('main h1')) === words['web.item.gone.title'] && asked(/\/api\/v1\/(layout|feed-posts)/, mark).length === 0, await text('main h1'));
        check(I, 'and nothing of it is left on the page', !(await js(`document.querySelector('main').innerText`)).includes('Soon gone'), (await js(`document.querySelector('main').innerText`)).slice(0, 120));
        await js(`history.back()`);
        await until(`${ui('feed')}`, 5000);
        await sleep(300);
        check(I, 'Back to the feed: its card is gone from the list too', (await count(`${home} [data-ui="feed-card"][data-item="${doomed.object.id}"]`)) === 0 && (await count(`${home} [data-ui="feed-card"]`)) > 5, await count(`${home} [data-ui="feed-card"]`));
        await js(`history.forward()`);
        await until(ui('item-gone'), 8000);
        check(I, 'Forward to it again: still “no longer available”, not “not found”', await js(`!!${ui('item-gone')}`), await text('main h1'));
    }

    // ---------- Phone width and right to left ----------
    {
        const sideways = () => js(`document.documentElement.scrollWidth - document.documentElement.clientWidth`);
        await viewport(390, 800);
        const wide = {};
        for (const path of ['/', '/updates', `/feed-posts/${pictures.object.id}`, `/feed-posts/${poll.object.id}`, `/people/${authorProfile}`, `/events/${event.id}`, '/people']) {
            await go(path);
            await until(`${ui('feed-card')} || ${ui('item-view')} || ${ui('people-list')} || ${ui('not-here-yet')}`, 8000);
            await sleep(200);
            wide[path.replace(/\d{6,}/, '…')] = await sideways();
        }
        check(S, 'at 390 px none of the member app’s pages scrolls sideways', Object.values(wide).every((w) => w <= 0), wide);
        await go('/');
        await until(ui('feed-card'));
        check(S, 'at 390 px the feed comes first, then the rest', await js(`(() => { const top = (s) => document.querySelector(s)?.getBoundingClientRect().top ?? -1; return top('[data-ui="feed"]') < top('[data-ui="member-home"] .facts') && top('[data-ui="feed"]') < top('.member-side'); })()`), await js(`[document.querySelector('[data-ui="feed"]')?.getBoundingClientRect().top, document.querySelector('[data-ui="member-home"] .facts')?.getBoundingClientRect().top]`));
        await shot('member-home-390');
        await go(`/feed-posts/${pictures.object.id}`);
        await until(ui('item-view'));
        await clickOn(`[data-ui="item-view"] [data-ui="media-open"]`);
        await until(`${ui('media-viewer')}?.open`, 8000);
        check(I, 'at 390 px the viewer fits the screen', (await sideways()) <= 0 && (await js(`(() => { const r = ${ui('media-viewer')}.querySelector('img').getBoundingClientRect(); return r.left >= 0 && r.right <= innerWidth && r.width > 100; })()`)), await js(`${ui('media-viewer')}.querySelector('img').getBoundingClientRect().width`));
        await js(`document.documentElement.dir = 'rtl'`);
        await key('ArrowLeft');
        check(I, 'right to left, ArrowLeft is the next picture', (await text(`[data-ui="viewer-where"]`)) === 'Picture 2 of 2', await text(`[data-ui="viewer-where"]`));
        await key('Escape');
        await sleep(150);
        check(I, 'and the item’s page doesn’t scroll sideways', (await sideways()) <= 0, await sideways());
        await viewport(1280, 800);
        await go('/');
        await until(ui('feed-card'));
        await js(`document.documentElement.dir = 'rtl'`);
        await sleep(200);
        check(S, 'right to left, the side column is at the left of the feed', await js(`document.querySelector('.member-side').getBoundingClientRect().left < document.querySelector('.member-main').getBoundingClientRect().left`) && (await sideways()) <= 0, await sideways());
        await shot('member-home-1280-rtl');
        await js(`document.documentElement.dir = 'ltr'`);
    }

    // ---------- Signed out: nothing of the member's stays ----------
    {
        await go('/');
        await until(ui('feed-card'));
        await clearSession();
        await go('/');
        check(S, 'signed out, the home is the guests’ again', await js(`!${ui('member-page')} && !!(${ui('guest-home')} ?? ${ui('landing-intro')})`), await js(`document.title`));
        // What a guest may not see, or never was: the not-found page, as a member gets, and not an empty one.
        for (const path of ['/posts/1', '/feed-posts/1', `/feed-posts/${members.object.id}`]) {
            await go(path);
            await until(ui('not-found'), 5000);
            check(S, `a guest at ${path.replace(/\d{2,}/, '{members only}')} is told the page isn’t there`, (await js(`!!${ui('not-found')}`)) && (await text('main h1')) === words['web.not_found.title'], await text('main'));
        }
        // The app's own drawing of a discussion, as the server's page has it: `cursor` makes the server answer the shell.
        for (const [how, path] of [['the server’s page', `/discussions/${question.id}`], ['the app’s', `/discussions/${question.id}?cursor=x`]]) {
            await go(path);
            await until(`document.querySelector('.block-comments .comments li')`, 8000);
            const seen = await js(`(() => { const d = document.querySelector('.block-discussion'); return { chips: [...d.querySelectorAll('.chip')].map((c) => c.textContent), poll: d.querySelector('[data-ui="poll"]')?.textContent, more: document.querySelector('.block-comments [data-ui="comments-sign-in"]')?.getAttribute('href'), replies: document.querySelector('.block-comments [data-ui="comment-replies"]')?.textContent }; })()`);
            check(S, `a guest reads a discussion’s poll and that it is resolved, on ${how}`, seen.chips.includes(words['web.discussions.resolved']) && !!seen.poll?.includes('Sea or hills?') && seen.poll.includes('Hills'), seen);
            check(S, `and that there is more under its comments than they see, with the way to it, on ${how}`, seen.replies?.includes('1') && seen.more === `/sign-in?next=${encodeURIComponent(`/discussions/${question.id}#comments`)}`, seen);
        }
        await shot('guest-discussion-1280');
    }
}
