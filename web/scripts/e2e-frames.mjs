// A list of rows in every frame its block may have (docs/web-studio.md, "A list of rows in its frame"): title, card and
// padding, each on or off, on a desktop and a phone, drawn by una-rs and by the app. Run by scripts/e2e.mjs in the
// owner's session; `E2E_ONLY=frames` runs it alone, and `E2E_ONLY=smoke` with the rest of what every pull request runs.
// Then the categories beside a list: a padded card with no title, and in one column a row of capsules alone.
// It makes seven pages and two discussions, and deletes them.

const ON = [true, false];
const FRAMES = ON.flatMap((title) => ON.flatMap((bg) => ON.map((padding) => ({ title, bg, padding }))));
const nameOf = (f) => ['title', 'bg', 'padding'].filter((part) => f[part]).join('+') || 'nothing';

/** Runs the checks. `confirmed` and `admin`: the owner's Node session, which makes the pages. */
export async function frameChecks({ api, admin, confirmed, js, until, go, check, send, sleep, clickOn, viewport, base }) {
    const S = 'frames';
    const tag = Date.now().toString(36);
    await viewport(1280, 800);
    const made = [];
    const list = (cell, title, frame, view) => ({ cell, kind: 'discussions.list', title, params: { limit: 3 }, url_overrides: true, design: { frame, ...(view ? { view } : {}) } });
    const page = async (uri, layout, blocks, design) => {
        await confirmed(admin);
        made.push((await api('POST', '/admin/layout/pages', { uri, layout, title: 'Frames', blocks, ...(design ? { design } : {}) }, admin.token)).id);
        return uri;
    };
    const talk = await api('POST', '/discussions', { title: 'A discussion in every frame a list has, with a title long enough for two lines on a phone', body_html: '<p>Its body.</p>' }, admin.token);
    // Another, so every list has two rows, and a space between them.
    const next = await api('POST', '/discussions', { title: 'The next row', body_html: '<p>Its body.</p>' }, admin.token);
    // What a block and its first row look like, from the block's own edges, so a page of them can be compared.
    const measure = (kind = 'discussions.list') => js(`(() => {
        const px = (n) => Math.round(n);
        return {
            sideways: document.documentElement.scrollWidth - document.documentElement.clientWidth,
            blocks: [...document.querySelectorAll('.block[data-kind="${kind}"]')].map((block) => {
                const b = block.getBoundingClientRect();
                const row = block.querySelector('.discussion-row, .discussion-card, .sidebar-row, .feed-card');
                const r = row.getBoundingClientRect();
                const s = getComputedStyle(row);
                const second = row.closest('li').nextElementSibling;
                const title = block.querySelector('.block-title');
                const words = title && document.createRange();
                words?.selectNodeContents(title);
                const lead = row.querySelector('.avatar, .avatar-monogram, img.avatar, .sidebar-row-icon');
                return {
                    card: getComputedStyle(block).backgroundColor !== 'rgba(0, 0, 0, 0)',
                    title: words ? px(words.getBoundingClientRect().left - b.left) : null,
                    lead: lead ? px(lead.getBoundingClientRect().left - b.left) : null,
                    row: [px(r.left - b.left), px(b.right - r.right)],
                    round: parseFloat(s.borderTopLeftRadius),
                    line: second ? getComputedStyle(second).borderTopColor !== 'rgba(0, 0, 0, 0)' && getComputedStyle(second).borderTopWidth !== '0px' : null,
                    top: px(r.top - b.top),
                    over: [px(parseFloat(s.paddingTop)), px(parseFloat(s.paddingBottom))],
                    apart: second ? px(second.querySelector('.discussion-row, .discussion-card, .sidebar-row, .feed-card').getBoundingClientRect().top - r.bottom) : null,
                };
            }),
        };
    })()`);
    // One rule for them all: the title over the rows' pictures; edge to edge and lined only on a card with no padding.
    const wrong = (seen, frames = FRAMES) =>
        frames.flatMap((f, i) => {
            const b = seen.blocks[i];
            const flush = f.bg && !f.padding;
            const ok =
                b &&
                b.card === f.bg &&
                (b.title !== null) === f.title &&
                (!f.title || Math.abs(b.title - b.lead) <= 1) &&
                (flush ? b.row[0] === 0 && b.row[1] === 0 && b.round === 0 : b.round >= 8) &&
                (f.bg && f.padding ? b.row[0] > 0 && b.row[1] > 0 && b.lead > b.row[0] : true) &&
                (!f.bg ? (f.padding ? b.row[0] === 0 && b.lead >= 12 : b.row[0] < 0 && b.lead === 0) : true) &&
                (b.line === null || b.line === flush);
            return ok ? [] : [{ frame: nameOf(f), ...b }];
        });
    const ready = (n) => until(`document.documentElement.dataset.ready !== undefined && document.querySelectorAll('.block[data-kind="discussions.list"] li').length >= ${n}`, 10000);
    try {
        const rows = await page(`/discussions/frames-${tag}`, 'single', FRAMES.map((f) => list('main', 'Discussions', f)));
        const others = await page(
            `/discussions/frames-more-${tag}`,
            'sidebar_right',
            [
                ...ON.flatMap((bg) => ON.map((padding) => list('main', 'Cards', { title: true, bg, padding }, 'row'))),
                ...ON.map((bg) => list('side', 'Side', { title: true, bg, padding: true })),
                ...ON.map((bg) => ({ cell: 'side', kind: 'identity.people', title: 'People', params: {}, design: { frame: { title: true, bg, padding: true } } })),
            ],
        );
        const edge = await page(`/discussions/frames-edge-${tag}`, 'single', FRAMES.map((f) => list('main', 'Discussions', f)), { padding_hidden_on: ['phone'] });

        await go(rows);
        await ready(8);
        const desktop = await measure();
        check(S, 'a list of rows holds together in every frame its block may have: its title over the rows’ pictures, rows edge to edge with lines on a card, rounded and inset with padding or no card', desktop.blocks.length === 8 && !wrong(desktop).length && desktop.sideways <= 0, { wrong: wrong(desktop), sideways: desktop.sideways });

        // Rounded, rows are spaced as the categories beside them are, from the menu's own tokens; lined, as they were.
        const spaced = (seen, [py, gap, lined]) =>
            seen.blocks.every((b, i) => {
                const flush = FRAMES[i].bg && !FRAMES[i].padding;
                return b.over.every((v) => v === (flush ? lined : py)) && b.apart === (flush ? 1 : gap);
            });
        await js(`document.documentElement.dataset.density = 'compact'`);
        await sleep(400);
        const tight = await measure();
        await js(`delete document.documentElement.dataset.density`);
        await sleep(400);
        check(
            S,
            'rows with a rounded fill are spaced as a menu’s: 6 px over and under what is in them and 4 px apart, 4 and 2 compact; rows with lines between them keep 12, 6 compact',
            spaced(desktop, [6, 4, 12]) && spaced(tight, [4, 2, 6]) && !wrong(tight).length,
            { standard: desktop.blocks.map((b) => [b.over, b.apart]), compact: tight.blocks.map((b) => [b.over, b.apart]), wrong: wrong(tight) },
        );

        // Rounded, the row's hover is a menu row's: its fill follows its corners.
        const at = await js(`(() => { const row = document.querySelectorAll('.block[data-kind="discussions.list"]')[7].querySelector('.discussion-row'); row.scrollIntoView({ block: 'center' }); const r = row.getBoundingClientRect(); return [r.x + r.width / 2, r.y + 4]; })()`);
        await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: at[0], y: at[1] });
        await sleep(350);
        const hovered = await js(`(() => { const s = getComputedStyle(document.querySelectorAll('.block[data-kind="discussions.list"]')[7].querySelector('.discussion-row')); return { fill: s.backgroundColor, round: parseFloat(s.borderTopLeftRadius) }; })()`);
        await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: 2, y: 2 });
        check(S, 'with no card, a hovered row is lit with rounded corners', hovered.fill !== 'rgba(0, 0, 0, 0)' && hovered.round >= 8, hovered);

        // What una-rs drew for guests is what the app draws, frame by frame.
        const html = await (await fetch(base + rows)).text();
        const served = [...html.matchAll(/<section class="block block-discussion_list"([^>]*)>/g)].map((m) => `${/data-surface="canvas"/.test(m[1]) ? 'none' : 'card'} ${/data-padding="(\w+)"/.exec(m[1])?.[1]}`);
        check(S, 'una-rs serves each block in the same frame', JSON.stringify(served) === JSON.stringify(FRAMES.map((f) => `${f.bg ? 'card' : 'none'} ${f.padding ? 'on' : 'off'}`)), served);

        await go(others);
        await ready(6);
        const more = await measure();
        const [cards, side] = [more.blocks.slice(0, 4), more.blocks.slice(4)];
        check(S, 'cards on a card are inset from its edges, with or without padding, and at the column’s edges with no card', cards.length === 4 && cards.every((c) => (c.card ? c.row[0] >= 12 && c.row[1] >= 12 : Math.abs(c.row[0]) <= 2)), cards);
        // People draws a frame of its own in the app (profiles/people.tsx).
        await until(`document.querySelectorAll('[data-kind="identity.people"]').length === 2`, 8000);
        const people = await js(`[...document.querySelectorAll('[data-kind="identity.people"]')].map((b) => getComputedStyle(b).backgroundColor !== 'rgba(0, 0, 0, 0)')`);
        check(S, 'a side column’s list is a card, or none as its frame says, and so are its people', side.length === 2 && side[0].card && !side[1].card && people.length === 2 && people[0] && !people[1], { side, people });

        // Emptied by its filters, a list keeps its frame: the title stays where it was.
        await go(`${rows}?period=day&q=zzz${tag}`);
        await until(`document.documentElement.dataset.ready !== undefined && document.querySelectorAll('[data-ui="list-empty"], [data-ui="block-empty"]').length === 8`, 10000);
        const bare = await js(`[...document.querySelectorAll('.block[data-kind="discussions.list"]')].map((block) => { const title = block.querySelector('.block-title'); const words = document.createRange(); if (title) words.selectNodeContents(title); const b = block.getBoundingClientRect(); return { rows: block.querySelectorAll(".discussion-row").length, title: title ? Math.round(words.getBoundingClientRect().left - b.left) : null, card: getComputedStyle(block).backgroundColor !== 'rgba(0, 0, 0, 0)' }; })`);
        check(S, 'a list its filters empty keeps its frame, its title where it was', bare.length === 8 && bare.every((b, i) => b.rows === 0 && b.title === desktop.blocks[i].title && b.card === desktop.blocks[i].card), bare);

        // The feed's list view is the same rows (member/feed.tsx), under a bar of its own.
        const feeds = await page(`/discussions/frames-feed-${tag}`, 'single', FRAMES.filter((f) => f.title).map((frame) => ({ cell: 'main', kind: 'timeline.home', title: 'Feed', params: {}, design: { frame } })));
        await go(feeds);
        await until(`document.querySelectorAll('.block-feed li').length >= 4`, 10000);
        const wasList = await js(`!!document.querySelector('.block-feed .feed-row')`);
        await clickOn('[data-ui="feed-view-list"]');
        await until(`document.querySelectorAll('.block-feed .feed-row').length >= 4 && !document.documentElement.hasAttribute('data-vt')`, 8000);
        const feed = await measure('timeline.home');
        await clickOn('[data-ui="feed-view-cards"]');
        await until(`document.querySelectorAll('.block-feed .feed-card').length >= 4 && !document.documentElement.hasAttribute('data-vt')`, 8000);
        const feedCards = await measure('timeline.home');
        if (wasList) await clickOn('[data-ui="feed-view-list"]');
        const offFeed = wrong(feed, FRAMES.filter((f) => f.title));
        check(S, 'a feed’s list view follows the same frames, and its cards are inset on a card', feed.blocks.length === 4 && !offFeed.length && feedCards.blocks.every((c) => (c.card ? c.row[0] >= 12 && c.row[1] >= 12 : Math.abs(c.row[0]) <= 2)), { offFeed, cards: feedCards.blocks });

        await viewport(390, 844);
        await go(rows);
        await ready(8);
        const phone = await measure();
        // A title of two lines on a phone: what marks it stays on its first.
        const marks = await js(`(() => {
            const row = [...document.querySelectorAll('.discussion-row')].find((r) => r.dataset.id === ${JSON.stringify(talk.id)});
            const line = row.querySelector('.discussion-row-title a').getClientRects()[0] ?? row.querySelector('.discussion-row-title a').getBoundingClientRect();
            const top = row.querySelector('.discussion-row-title a').getBoundingClientRect().top;
            const mark = document.createElement('span');
            mark.className = 'disc-reply-mark';
            mark.innerHTML = '<svg class="icon" viewBox="0 0 24 24"></svg>';
            row.querySelector('.discussion-row-title').prepend(mark);
            const m = mark.firstChild.getBoundingClientRect();
            const height = row.querySelector('.discussion-row-title a').getBoundingClientRect().height;
            mark.remove();
            return { mark: Math.round(m.top + m.height / 2 - top), title: Math.round(height), line: Math.round(line.height) };
        })()`);
        check(S, 'on a phone too, and no frame makes the page scroll sideways', phone.blocks.length === 8 && !wrong(phone).length && phone.sideways <= 0, { wrong: wrong(phone), sideways: phone.sideways });
        check(S, 'the mark before a title of two lines is level with its first line', marks.title > 30 && marks.mark > 4 && marks.mark < 16, marks);
        await go(edge);
        await ready(8);
        const flush = await measure();
        check(S, 'nor on a page whose own padding is off, where a row’s fill stops at the screen’s edge', flush.blocks.length === 8 && flush.sideways <= 0 && flush.blocks.every((b) => b.row[0] >= 0 && (b.title === null || Math.abs(b.title - b.lead) <= 1)), flush);

        // The categories: what a site comes with, and every frame an operator may give them.
        const facet = () => js(`(() => {
            const px = (n) => Math.round(n);
            const list = document.querySelector('.block[data-kind="discussions.list"]').getBoundingClientRect();
            const before = document.querySelector('main .page-head')?.getBoundingClientRect().bottom ?? 0;
            return {
                sideways: document.documentElement.scrollWidth - document.documentElement.clientWidth,
                blocks: [...document.querySelectorAll('.block[data-kind="discussions.categories"]')].map((block) => {
                    const s = getComputedStyle(block);
                    const b = block.getBoundingClientRect();
                    const title = block.querySelector('.block-title')?.getBoundingClientRect();
                    const [first, second] = [...block.querySelectorAll('.categories-item')].map((a) => a.getBoundingClientRect());
                    return {
                        card: s.backgroundColor !== 'rgba(0, 0, 0, 0)' || s.boxShadow !== 'none',
                        title: !!title && title.width > 1,
                        inset: [px(first.left - b.left), px(first.top - b.top)],
                        left: px(first.left), high: px(first.height), tall: px(b.height),
                        row: Math.abs(first.top - second.top) < 1,
                        over: px(first.top - before), under: px(list.top - first.bottom),
                    };
                }),
            };
        })()`);
        const seen = (n) => until(`document.documentElement.dataset.ready !== undefined && document.querySelectorAll('.block[data-kind="discussions.categories"] .categories-item').length >= ${2 * n} && document.querySelectorAll('.block[data-kind="discussions.list"] li').length > 0`, 10000);
        await viewport(1280, 800);
        await go('/discussions');
        await seen(1);
        const built = await facet();
        check(S, 'on /discussions the categories come as a padded card with no title, their rows as far from its top as from its sides', built.blocks.length === 1 && built.blocks[0].card && !built.blocks[0].title && !built.blocks[0].row && built.blocks[0].inset.join() === '8,8', built);
        await viewport(390, 844);
        await go('/discussions');
        await seen(1);
        const strip = await facet();
        const alone = (b) => !b.card && !b.title && b.row && b.high === b.tall;
        check(S, 'on a phone they are the capsules alone, at the page’s edge and 16 px from what is over and under them', strip.blocks.length === 1 && alone(strip.blocks[0]) && strip.blocks[0].left === 16 && strip.blocks[0].over === 16 && strip.blocks[0].under === 16 && strip.sideways <= 0, strip);

        const categories = (frame) => ({ cell: 'side', kind: 'discussions.categories', title: 'Categories', params: {}, ...(frame ? { design: { frame } } : {}) });
        const facetPage = (name, design, layout = 'sidebar_left') => page(`/discussions/frames-${name}-${tag}`, layout, [...[null, ...FRAMES].map((f) => ({ ...categories(f), cell: layout === 'single' ? 'main' : 'side' })), list('main', 'Discussions', FRAMES[0])], design);
        const [facets, edged, single] = [await facetPage('facets'), await facetPage('facets-edge', { padding_hidden_on: ['phone'] }), await facetPage('facets-single', { padding_hidden_on: ['phone'] }, 'single')];
        const narrow = [];
        for (const [uri, width] of [[facets, 390], [facets, 900], [edged, 390], [single, 390]]) {
            await viewport(width, 844);
            await go(uri);
            await seen(9);
            narrow.push(await facet());
        }
        check(S, 'so are they whatever their frame, on a phone and a tablet, in a side column or the only one, and none makes a page scroll sideways', narrow.every((n) => n.blocks.length === 9 && n.blocks.every((b) => alone(b) && b.left >= 4) && n.sideways <= 0), narrow);
        const named = await js(`[...document.querySelectorAll('.block[data-kind="discussions.categories"] nav')].every((n) => n.getAttribute('aria-label'))`);
        check(S, 'and the row still has a name for screen readers', named === true, named);
    } finally {
        await viewport(1280, 800);
        await confirmed(admin);
        for (const id of made) await api('DELETE', `/admin/layout/pages/${id}`, undefined, admin.token);
        for (const { id } of [talk, next]) await api('DELETE', `/discussions/${id}`, undefined, admin.token);
    }
}
