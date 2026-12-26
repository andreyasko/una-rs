// Stage 4f's browser checks, run by scripts/e2e.mjs inside the notifications scenario, with its member signed
// in (no sign-in and no account of their own: the run is at una-rs's limits, scripts/e2e.mjs "Accounts"):
//
// - notification rows about an item are links to it, with the comment in view (a reply's parent opened first),
//   named under the sentence by what the API says the item is called; one about an item the member may no
//   longer see is a plain row with nothing of it;
// - a poll is voted in on its page: answers as radio buttons and a Vote button, the results after, live as
//   others vote, its author removing it;
// - who reacted opens from the reaction count: a tab for all and one a kind, a page at a time;
// - with reactions, comments and uploads switched off in Studio, a page that is open follows, with no reload: files
//   aren't taken by a paste either, an item keeps its count of reactions, which opens, with no way to add one, and a
//   comment being written isn't lost.
//
// Words are compared with the catalog the server serves (`words`).

export async function linksChecks(t) {
    const { api, js, until, go, key, clickOn, check, ui, sleep, words, fill, sent, requests, viewport, shot, alone, send, focused } = t;
    const { nina, ninaId, other, editor, staff, admin, confirmed, posts, yuriPost, ninaComment } = t;
    const s = 'links';
    const q = (selector) => `document.querySelector(${JSON.stringify(selector)})`;
    const asNina = (path) => api('GET', path, undefined, nina.token);
    const rowsOf = (within) =>
        js(`[...document.querySelectorAll('${within} [data-ui="notification"]')].map((r) => ({ id: r.dataset.id, kind: r.dataset.kind, href: r.querySelector('a')?.getAttribute('href') ?? null, about: r.querySelector('[data-ui="notification-about"]')?.textContent ?? null }))`);
    /** Where a row about an item leads, from what the API says it is about. */
    const target = (n) => (n.item?.path ? `${n.item.path}${n.item.comment_id ? (n.item.comment_parent_id ? `#comment-${n.item.comment_id}-in-${n.item.comment_parent_id}` : `#comment-${n.item.comment_id}`) : ''}` : null);
    const ITEM_KINDS = ['social.comment', 'social.reply', 'social.reacted', 'social.mentioned', 'timeline.reposted', 'discussions.reply'];

    // ---------- Links from notifications ----------
    await api('POST', `/content/${posts[2].object.id}/comments`, { body: 'Third time lucky' }, other.token);
    for (let i = 0; i < 50 && (await asNina('/notifications?limit=1')).items[0]?.kind !== 'social.comment'; i++) await sleep(200);
    const listed = (await asNina('/notifications?limit=100')).items;
    const reply = listed.find((n) => n.kind === 'social.reply');
    const comment = listed.find((n) => n.kind === 'social.comment' && n.object_id === posts[0].object.id);
    check(
        s,
        "the API says what a notification is about: the item's kind, page and words, the comment, and the comment a reply answers",
        comment?.item?.kind === 'feed_post' && comment.item.path === `/feed-posts/${posts[0].object.id}` && comment.item.title === "Nina's note 1" && !!comment.item.comment_id && reply?.item?.path === `/feed-posts/${yuriPost.object.id}` && reply.item.comment_parent_id === ninaComment.id,
        { comment: comment?.item, reply: reply?.item },
    );

    await go('/notifications');
    await until(`document.querySelectorAll('[data-ui="notifications"] [data-ui="notification"]').length >= 20`, 10000);
    const rows = await rowsOf('[data-ui="notifications"]');
    // Each row is looked up among the newest hundred: notifications still arriving after the page drew (the scenario's
    // reactions) would push its rows out of the newest twenty.
    const page = (await asNina('/notifications?limit=100')).items;
    const about = rows.filter((r) => ITEM_KINDS.includes(r.kind));
    const wrong = about.filter((r) => {
        const n = page.find((x) => x.id === r.id);
        return !n || r.href !== target(n) || r.about !== n.item.title;
    });
    check(s, 'on the page every row about an item is a link to it, with the comment in view, and says what the item is called', about.length >= 3 && wrong.length === 0, wrong.length ? wrong : about.slice(0, 3));

    // The quick view's rows are the same: the newest, a comment, leads to it; followed, the comment is in view and focused.
    await go('/');
    await until(ui('bell-trigger'), 8000);
    await js(`${ui('bell-trigger')}.focus()`);
    await key('Enter');
    await until(`document.querySelectorAll('[data-ui="bell"] [data-ui="notification"]').length > 0`, 10000);
    await sleep(300);
    const quick = (await rowsOf('[data-ui="bell"]'))[0];
    const newest = (await asNina('/notifications?limit=1')).items[0];
    check(s, "in the bell's quick view a comment's row leads to it, as the API names it", quick?.kind === 'social.comment' && quick.href === target(newest) && quick.href.startsWith(`/feed-posts/${posts[2].object.id}#comment-`), { quick, item: newest.item });
    await clickOn('[data-ui="bell"] [data-ui="notification"] a');
    const commentId = newest.item.comment_id;
    const atComment = await until(`location.pathname === '/feed-posts/${posts[2].object.id}' && document.activeElement?.id === 'comment-${commentId}'`, 10000);
    const inView = await js(`(() => { const r = document.getElementById('comment-${commentId}')?.getBoundingClientRect(); return !!r && r.top >= 0 && r.bottom <= innerHeight && 'target' in document.getElementById('comment-${commentId}').dataset; })()`);
    check(s, 'following it opens the item with that comment in view, marked and focused', atComment && inView, { path: await js('location.pathname'), focus: await focused() });

    // A reply: its parent's replies are opened first.
    await go('/notifications');
    await until(`document.querySelector('[data-ui="notifications"] [data-ui="notification"][data-id="${reply.id}"] a')`, 10000);
    const replyRow = `[data-ui="notifications"] [data-ui="notification"][data-id="${reply.id}"] a`;
    const atReplyNow = `location.pathname === '/feed-posts/${yuriPost.object.id}' && document.activeElement?.id === 'comment-${reply.item.comment_id}'`;
    await clickOn(replyRow);
    let atReply = await until(atReplyNow, 6000);
    // On a slow runner the list may draw its rows again between the measure and the click, which then only focuses
    // the old link: still on the list, the row is clicked once more. Where the row leads is what is checked here.
    if (!atReply && (await js('location.pathname')) === '/notifications') {
        await clickOn(replyRow);
        atReply = await until(atReplyNow, 10000);
    }
    const nested = await js(`!!document.querySelector('#comment-${ninaComment.id} [data-ui="replies"] #comment-${reply.item.comment_id}') && ${q(`#comment-${ninaComment.id} [data-ui="replies-toggle"]`)}?.getAttribute('aria-expanded')`);
    check(s, "a reply's row opens the replies it is among and focuses it", atReply && nested === 'true', { focus: await focused(), nested });
    await shot('links-reply-1280-light');

    // Denied: the item is gone. The row is still there, but leads nowhere and names nothing of it.
    await api('DELETE', `/feed-posts/${yuriPost.object.id}`, undefined, other.token);
    await go('/notifications');
    await until(`document.querySelector('[data-ui="notifications"] [data-ui="notification"][data-id="${reply.id}"]')`, 10000);
    const gone = (await rowsOf('[data-ui="notifications"]')).find((r) => r.id === reply.id);
    const apiGone = (await asNina('/notifications?limit=100')).items.find((n) => n.id === reply.id);
    check(s, 'a row about an item the member may no longer see is plain: no link, no title, and the API names nothing of it', gone && gone.href === null && gone.about === null && apiGone?.item === null, { gone, item: apiGone?.item });

    // ---------- Polls ----------
    const poll = await api('POST', '/feed-posts', { body_html: '<p>Settle it</p>', poll: { question: 'Tea or coffee?', options: ['Tea', 'Coffee'] } }, other.token);
    const pollId = poll.object.poll.id;
    const box = '[data-ui="item-view"] [data-ui="poll"]';
    await go(`/feed-posts/${poll.object.id}`);
    await until(`${q(`${box} [data-ui="poll-choice"]`)}`, 10000);
    const form = await js(`({ choices: document.querySelectorAll('${box} [data-ui="poll-choice"]').length, type: ${q(`${box} [data-ui="poll-choice"]`)}.type, legend: ${q(`${box} legend`)}?.textContent, vote: ${q(`${box} [data-ui="poll-vote"]`)}?.textContent.trim(), final: ${q(`${box} [data-ui="poll-voters"]`)}?.textContent, remove: !!${q(`${box} [data-ui="poll-remove"]`)} })`);
    check(s, 'a poll one may vote in is its answers as radio buttons with a Vote button, saying a vote is final; not the author, no Remove', form.choices === 2 && form.type === 'radio' && form.legend === 'Tea or coffee?' && form.vote === words['web.poll.vote'] && form.final.includes(words['web.poll.final']) && !form.remove, form);

    // The results first, where the poll shows them to everyone, and back.
    await js(`${q(`${box} [data-ui="poll-see"]`)}.focus()`);
    await key('Enter');
    const peek = await until(`${q(`${box} [data-ui="poll-results"]`)} && document.activeElement === ${q(`${box} [data-ui="poll-back"]`)}`, 4000);
    await key('Enter');
    const back = await until(`${q(`${box} [data-ui="poll-choice"]`)} && document.activeElement === ${q(`${box} [data-ui="poll-choice"]`)}`, 4000);
    check(s, '"See results" shows them before voting, focus on "Back to voting", which brings the answers back with focus on them', peek && back, await focused());

    // Vote with nothing chosen: said at the poll, focus on the answers, nothing sent.
    const votes = () => sent.filter((r) => r.method === 'PUT' && r.url.endsWith(`/api/v1/polls/${pollId}/vote`)).length;
    await js(`${q(`${box} [data-ui="poll-vote"]`)}.focus()`);
    await key('Enter');
    const choose = await until(`${q(`${box} [data-ui="poll-error"]`)}?.textContent === ${JSON.stringify(words['web.poll.choose'])} && document.activeElement === ${q(`${box} [data-ui="poll-choice"]`)}`, 4000);
    check(s, 'Vote with no answer chosen says so at the poll, puts focus on the answers and sends nothing', choose && votes() === 0, { error: await js(`${q(`${box} [data-ui="poll-error"]`)}?.textContent`), votes: votes() });

    // By keyboard: the arrow picks Coffee, Enter on Vote counts it.
    await key('ArrowDown');
    await js(`${q(`${box} [data-ui="poll-vote"]`)}.focus()`);
    await key('Enter');
    const counted = await until(`${q(`${box} [data-ui="poll-results"]`)} && ${q(`${box} [data-ui="poll-said"]`)}?.textContent === ${JSON.stringify(words['web.poll.counted'])}`, 8000);
    // Focus comes a frame after the results are drawn.
    await until(`document.activeElement === ${q(`${box} [data-ui="poll-results-box"]`)}`, 4000);
    const result = await js(`({ shares: [...document.querySelectorAll('${box} [data-ui="poll-share"]')].map((e) => e.textContent), yours: ${q(`${box} li.voted .poll-title`)}?.firstChild?.textContent, voters: ${q(`${box} [data-ui="poll-voters"]`)}?.textContent, focus: document.activeElement === ${q(`${box} [data-ui="poll-results-box"]`)}, form: !!${q(`${box} [data-ui="poll-form"]`)} })`);
    const apiPoll = await api('GET', `/polls/${pollId}`, undefined, nina.token);
    check(s, 'voting counts it with one request: the results, "Your vote" on the answer chosen, said once, focus on them, and no way to vote again', counted && votes() === 1 && result.yours === 'Coffee' && result.shares.join() === '0%,100%' && result.voters.startsWith('1 vote') && result.focus && !result.form && apiPoll.viewer.voted === apiPoll.options[1].id, { result, votes: votes() });

    // Live: another votes, and the page follows without asking.
    requests.length = 0;
    await api('PUT', `/polls/${pollId}/vote`, { option_id: apiPoll.options[0].id }, editor.token);
    const live = await until(`[...document.querySelectorAll('${box} [data-ui="poll-share"]')].map((e) => e.textContent).join() === '50%,50%'`, 15000);
    check(s, 'another vote shows by the stream: 50% each, with no request from the page', live && !requests.some((u) => u.includes(`/polls/${pollId}`) || u.includes('/layout/')), { shares: await js(`[...document.querySelectorAll('${box} [data-ui="poll-share"]')].map((e) => e.textContent)`), asked: requests.filter((u) => u.includes('/api/')) });
    let twice = null;
    try {
        await api('PUT', `/polls/${pollId}/vote`, { option_id: apiPoll.options[0].id }, nina.token);
    } catch (e) {
        twice = e.message;
    }
    check(s, 'a vote is final at the API too: a second is refused (already_voted)', /409|already_voted/.test(twice ?? ''), twice);

    // A poll that hides its results until one votes: nothing to peek at.
    const hidden = await api('POST', '/feed-posts', { body_html: '<p>Guess</p>', poll: { question: 'Left or right?', options: ['Left', 'Right'], hidden_results: true } }, other.token);
    await go(`/feed-posts/${hidden.object.id}`);
    await until(`${q(`${box} [data-ui="poll-choice"]`)}`, 10000);
    check(s, 'a poll hiding its results until one votes offers no "See results"', !(await js(`!!${q(`${box} [data-ui="poll-see"]`)}`)), await js(`${q(box)}?.textContent`));

    // The author removes her own poll, after the question.
    const mine = await api('POST', '/feed-posts', { body_html: '<p>Mine to ask</p>', poll: { question: 'Morning or evening?', options: ['Morning', 'Evening'] } }, nina.token);
    await go(`/feed-posts/${mine.object.id}`);
    await until(`${q(`${box} [data-ui="poll-remove"]`)}`, 10000);
    await js(`${q(`${box} [data-ui="poll-remove"]`)}.focus()`);
    await key('Enter');
    const asked = await until(`${ui('delete-confirm')}`, 8000);
    const question = await js(`document.querySelector('[data-ui="prompt"] .ui-dialog-title')?.textContent`);
    await clickOn('[data-ui="delete-confirm"]');
    const removed = await until(`!${q(box)} && document.activeElement === ${q('[data-ui="item-view"]')}`, 8000);
    let after = 'there';
    try {
        await api('GET', `/polls/${mine.object.poll.id}`, undefined, nina.token);
    } catch (e) {
        after = e.message;
    }
    check(s, 'its author removes a poll after the question: it leaves the item, focus goes to the item, and the API has it no more', asked && question === words['web.social.delete.poll'] && removed && /404/.test(after), { question, removed, after, focus: await focused() });

    // ---------- Who reacted ----------
    // Nina's first note: Yuri liked it (the notifications scenario); two more react, one of another kind.
    const reacted = posts[0].object.id;
    await api('PUT', `/content/${reacted}/reaction`, { kind: 'love' }, editor.token);
    await api('PUT', `/content/${reacted}/reaction`, { kind: 'like' }, staff.token);
    await go(`/feed-posts/${reacted}`);
    const opener = '[data-ui="item-view"] [data-ui="reactors-open"]';
    await until(`${q(opener)}?.textContent.trim() === '3'`, 10000);
    const name = await js(`${q(opener)}.getAttribute('aria-label')`);
    check(s, 'the reaction count is a button of its own, named by the count and what it opens', name === words['web.reactors.open'].replace(/\{count, plural, one \{[^}]*\} other \{([^}]*)\}\}/, (_, other) => other.replace('#', '3')), name);

    // Two a page, so the list has a next page to read. The counts by kind, which the tabs are made from, are kept back
    // until the sheet has taken focus.
    const counts = [];
    let keepBack = true;
    const goOn = (requestId) => void send('Fetch.continueRequest', { requestId });
    const restore = alone('Fetch.requestPaused', (p) => {
        const url = new URL(p.request.url);
        if (url.pathname.endsWith('/social')) return keepBack ? void counts.push(p.requestId) : goOn(p.requestId);
        if (url.pathname.endsWith('/reactions') && url.pathname.includes('/content/')) url.searchParams.set('limit', '2');
        void send('Fetch.continueRequest', { requestId: p.requestId, url: url.href });
    });
    await send('Fetch.enable', { patterns: [{ urlPattern: '*/api/v1/content/*/reactions*' }, { urlPattern: `*/api/v1/content/${reacted}/social` }] });
    try {
        await js(`${q(opener)}.focus()`);
        await key('Enter');
        const onAll = `document.activeElement?.dataset.ui === 'reactors-tab' && document.activeElement.dataset.kind === ''`;
        const took = await until(onAll, 10000);
        await sleep(300);
        keepBack = false;
        counts.forEach(goOn);
        const kindsCame = await until(`document.querySelectorAll('[data-ui="reactors-tab"]').length === 3`, 8000);
        await sleep(100);
        check(s, "the kinds' tabs, coming once the sheet is open, leave focus on the tab it went to", took && kindsCame && (await js(onAll)), { took, kindsCame, keptBack: counts.length, focus: await focused() });
        const opened = await until(`document.querySelectorAll('[data-ui="reactors"] [data-ui="reactor"]').length === 2 && document.activeElement?.closest('[data-ui="sheet"]')`, 10000);
        const tabs = await js(`[...document.querySelectorAll('[data-ui="reactors-tab"]')].map((b) => [b.dataset.kind, b.getAttribute('aria-selected'), b.getAttribute('aria-label')])`);
        const inside = await js(`!!document.activeElement?.closest('[data-ui="sheet"]')`);
        const people = (await api('GET', `/content/${reacted}/reactions`, undefined, nina.token)).items;
        check(
            s,
            'pressed, it opens who reacted: a tab for all (selected) and one a kind with their counts, focus inside, the first page of people',
            opened && inside && tabs.length === 3 && tabs[0][0] === '' && tabs[0][1] === 'true' && tabs[0][2] === fill('web.reactors.all', { count: 3 }) && tabs.some((x) => x[0] === 'like' && x[2] === fill('web.reactors.kind', { kind: words['reaction.like'], count: 2 })) && tabs.some((x) => x[0] === 'love'),
            { tabs, focus: await focused() },
        );
        const first = await js(`[...document.querySelectorAll('[data-ui="reactors"] [data-ui="reactor"]')].map((r) => [r.dataset.profile, r.querySelector('.reactor-name').textContent, r.querySelector('.reactor-kind')?.getAttribute('aria-label')])`);
        check(s, 'each person is a link with their name and, under all, the kind they gave, newest first as the API lists them', first.map((r) => r[0]).join() === people.slice(0, 2).map((r) => r.profile.id).join() && first.every((r, i) => r[1] === people[i].profile.display_name && r[2] === words[`reaction.${people[i].kind}`]), { first, api: people.map((r) => [r.profile.id, r.kind]) });
        await js(`${ui('reactors-more')}.focus()`);
        await key('Enter');
        const third = await until(`document.querySelectorAll('[data-ui="reactors"] [data-ui="reactor"]').length === 3 && !${ui('reactors-more')}`, 8000);
        // Focus follows the row it goes to; a key pressed before it has moved would be that row's.
        await until(`document.activeElement?.closest('[data-ui="reactor"]')`, 5000);
        const focusThird = await js(`document.activeElement?.closest('[data-ui="reactor"]')?.dataset.profile`);
        check(s, '"Show more" reads the next page by its cursor and moves focus to the first it added; at the end the button goes', third && focusThird === people[2].profile.id, { focusThird, rows: await js(`document.querySelectorAll('[data-ui="reactor"]').length`) });

        // The arrows move between the tabs, each read when first shown, of its kind alone.
        await js(`${q('[data-ui="reactors-tab"][aria-selected="true"]')}.focus()`);
        await key('ArrowRight');
        const likes = await until(`${q('[data-ui="reactors-tab"][data-kind="like"]')}?.getAttribute('aria-selected') === 'true' && document.activeElement?.dataset.kind === 'like' && document.querySelectorAll('[data-ui="reactors"] [data-ui="reactor"]').length === 2`, 8000);
        const kinds = await js(`[...document.querySelectorAll('[data-ui="reactors"] [data-ui="reactor"]')].map((r) => r.dataset.kind)`);
        const askedLike = sent.filter((r) => r.method === 'GET' && /\/api\/v1\/content\/\d+\/reactions\?kind=like/.test(r.url)).length;
        check(s, 'Arrow Right selects the next tab and focuses it: that kind alone, asked for once', likes && kinds.every((k) => k === 'like') && askedLike === 1, { kinds, askedLike, focus: await focused() });
        await shot('reactors-1280-light');
        await key('Escape');
        const closed = await until(`!${ui('reactors')} && document.activeElement === ${q(opener)}`, 6000);
        check(s, 'Escape closes it and gives focus back to the count', closed, await focused());

        // A phone: the sheet fits; following a person closes it and goes to their profile.
        await viewport(390, 844);
        await js(`${q(opener)}.focus()`);
        await key('Enter');
        // Once it has slid in and has focus, so the press lands on the link.
        await until(`document.querySelectorAll('[data-ui="reactors"] [data-ui="reactor"]').length >= 2 && document.activeElement?.closest('[data-ui="sheet"]')`, 8000);
        await sleep(400);
        const fits = await js(`(() => { const r = ${ui('sheet')}.getBoundingClientRect(); return document.documentElement.scrollWidth <= document.documentElement.clientWidth && r.left >= 0 && r.right <= innerWidth; })()`);
        await shot('reactors-390-light');
        const to = await js(`${q('[data-ui="reactor"] .reactor-name')}.getAttribute('href')`);
        await clickOn('[data-ui="reactor"] .reactor-name');
        const went = await until(`location.pathname === ${JSON.stringify(to)} && !${ui('reactors')}`, 8000);
        check(s, 'at 390 px the sheet fits; following a person closes it and opens their profile', fits && went, { fits, to, path: await js('location.pathname') });
    } finally {
        await send('Fetch.disable');
        restore();
        await viewport(1280, 800);
    }

    // ---------- Reactions, comments and uploads switched off while a page is open ----------
    const SWITCHES = '/admin/settings/feature_switches';
    // Confirmed anew, whatever is left of the last time, so that putting them back can't be refused.
    admin.confirmedUntil = 0;
    await confirmed(admin);
    const were = (await api('GET', '/admin/settings', undefined, admin.token)).find((g) => g.key === 'feature_switches').value;
    const switched = (now) => api('PUT', SWITCHES, { ...were, ...now }, admin.token);
    // A hint reaches who is connected when it is sent: the page's stream has to be open before a switch is saved.
    const streaming = () => until(`performance.getEntriesByName('una-realtime-live').length > 0`, 15000);
    const paste = (text) =>
        js(`(() => { const d = new DataTransfer(); d.items.add(new File(['x'], 'pasted.png', { type: 'image/png' })); if (${JSON.stringify(text)}) d.setData('text/plain', ${JSON.stringify(text)}); ${ui('editor-text')}.dispatchEvent(new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData: d })); })()`);
    try {
        await go(`/people/${ninaId}`);
        await until(ui('compose-open'), 8000);
        await clickOn('[data-ui="compose-open"]');
        const offered = await until(ui('compose-attach'), 8000);
        await streaming();
        await switched({ uploads_enabled: false });
        const followed = await until(`${ui('editor-text')} && !${ui('compose-attach')}`, 8000);
        check(s, 'uploads switched off in Studio: the open composer stops offering Attach, with no reload', offered && followed, { offered, followed });
        const uploads = () => sent.filter((r) => r.method === 'POST' && r.url.endsWith('/api/v1/uploads')).length;
        const upBefore = uploads();
        const refusals = `[...document.querySelectorAll('[data-ui="toast"]')].filter((e) => e.textContent.includes(${JSON.stringify(words['web.editor.no_files'])})).length`;
        await js(`${ui('editor-text')}.focus()`);
        await paste('');
        const saysSo = await until(`${refusals} === 1`, 6000);
        // A file copied from its folder comes with its name for text.
        await paste('pasted.png');
        const named = (await until(`${refusals} === 2`, 6000)) && !(await js(`${ui('editor-text')}.textContent.includes('pasted.png')`));
        await paste('Words copied with their picture');
        const kept = await until(`${ui('editor-text')}.textContent.includes('Words copied with their picture')`, 3000);
        check(s, 'a file pasted there, with its name for text or none, is said not to be taken and nothing is sent; text copied with a picture of it is pasted as text', saysSo && named && kept && uploads() === upBefore, { saysSo, named, kept, sent: uploads() - upBefore });
        await clickOn('[data-ui="compose-cancel"]');

        // An item that is open, with the choice of reactions open over it.
        const react = '[data-ui="item-view"] [data-ui="item-bar"] [data-ui="react"]';
        const choice = '[data-ui="react-kinds"]';
        const box = '[data-ui="thread"] [data-ui="comment-box"]';
        await go(`/feed-posts/${reacted}`);
        await until(`${q(opener)} && ${q(react)} && ${q(box)}`, 10000);
        await streaming();
        await js(`(window.__page = 'the same', ${q(react)}.focus())`);
        await key('ArrowDown');
        const chose = await until(`${q(choice)} && document.activeElement?.dataset.kind`, 8000);
        await switched({ reactions_enabled: false, comments_enabled: false });
        const left = await until(`!${q(react)} && !${q(choice)} && !${q(box)}`, 8000);
        const bar = await js(`({ count: ${q(opener)}?.textContent.trim(), icon: !!${q(`${opener} .icon, ${opener} svg`)}, same: window.__page === 'the same' })`);
        check(s, 'reactions and comments switched off: an open item loses React, the choice that was open and the comment box, keeps its count, and isn’t loaded again', chose && left && bar.count === '3' && bar.icon && bar.same, { chose, left, ...bar });
        await shot('reactions-off-1280-light');
        await clickOn(opener);
        const listed = await until(`document.querySelectorAll('[data-ui="reactors"] [data-ui="reactor"]').length === 3`, 10000);
        await key('Escape');
        const back = await until(`!${ui('reactors')} && document.activeElement === ${q(opener)}`, 6000);
        check(s, 'the count alone opens who reacted, and has focus back from it', listed && back, { listed, back });

        // On again: another button, which the choice opens at.
        await switched({});
        await until(`${q(react)} && ${q(box)}`, 8000);
        await js(`${q(react)}.focus()`);
        await key('ArrowDown');
        await until(`${q(choice)} && document.activeElement?.dataset.kind`, 8000);
        await sleep(300);
        const near = await js(`(() => { const a = ${q(react)}.getBoundingClientRect(), b = ${q(choice)}.getBoundingClientRect(); return { gap: Math.round(Math.min(Math.abs(a.top - b.bottom), Math.abs(b.top - a.bottom))), over: b.left <= a.right && b.right >= a.left }; })()`);
        await key('Escape');
        const returned = await until(`!${q(choice)} && document.activeElement === ${q(react)}`, 6000);
        check(s, 'on again on the same page: React is back, its choice opens beside it and gives focus back to it', near.gap <= 24 && near.over && returned && (await js(`window.__page === 'the same'`)), { near, returned, focus: await focused() });

        // One's own reaction, and words in the comment box, are there still when they are switched off.
        await key('Enter');
        await until(`${q(react)}.getAttribute('aria-pressed') === 'true' && ${q(react)}.getAttribute('aria-busy') !== 'true'`, 8000);
        await js(`(() => { const a = ${q(`${box} textarea`)}; a.value = 'Half a thought'; a.dispatchEvent(new Event('input', { bubbles: true })); })()`);
        await switched({ reactions_enabled: false, comments_enabled: false });
        const closedToo = await until(`!${q('[data-ui="item-view"] [data-ui="react-more"]')}`, 8000);
        const words2 = await js(`${q(`${box} textarea`)}?.value`);
        await js(`${q(react)}.focus()`);
        await key('Enter');
        const took = await until(`!${q(react)} && ${q(opener)}?.textContent.trim() === '3' && document.activeElement === ${q(opener)}`, 8000);
        let mine = true;
        for (let i = 0; i < 40 && mine; i++, await sleep(100)) mine = (await api('GET', `/content/${reacted}/reactions`, undefined, nina.token)).items.some((r) => r.profile.id === ninaId);
        check(s, 'switched off, one’s own reaction can be taken back, focus going to the count; a comment half written keeps its box', closedToo && took && !mine && words2 === 'Half a thought', { closedToo, took, mine, words2, focus: await focused() });
        await js(`(() => { const a = ${q(`${box} textarea`)}; a.value = ''; a.dispatchEvent(new Event('input', { bubbles: true })); })()`);
        check(s, 'and emptied, the box goes', await until(`!${q(box)}`, 4000));

        // That reaction was taken back while they were off, so the stream answered the item anew, for one who may not.
        await switched({});
        const again = await until(`${q(react)} && ${q(box)}`, 10000);
        check(s, 'on again, an item the stream answered while they were off has React and its comment box back too', again && (await js(`window.__page === 'the same'`)), { again });

        // A reply half written as comments go: refused, its words are there still, with why.
        const said = await api('POST', `/content/${reacted}/comments`, { body: 'Something to answer' }, other.token);
        const row = `#comment-${said.id}`;
        await go(`/feed-posts/${reacted}`);
        await until(q(`${row} [data-ui="reply"]`), 10000);
        await streaming();
        await clickOn(`${row} [data-ui="reply"]`);
        await until(q(`${row} [data-ui="reply-box"] textarea`), 4000);
        await js(`(() => { const a = ${q(`${row} [data-ui="reply-box"] textarea`)}; a.value = 'Half an answer'; a.dispatchEvent(new Event('input', { bubbles: true })); })()`);
        await switched({ comments_enabled: false });
        const noReply = await until(`!${q(`${row} [data-ui="reply"]`)}`, 8000);
        await clickOn(`${row} [data-ui="reply-box-submit"]`);
        const why = await until(`${q(`${row} [data-ui="reply-box"]`)}?.textContent.includes(${JSON.stringify(words['problem.feature_off'])})`, 8000);
        const answer = await js(`({ words: ${q(`${row} [data-ui="reply-box"] textarea`)}?.value, focus: document.activeElement === ${q(`${row} [data-ui="reply-box"] textarea`)}, rows: document.querySelectorAll('${row} [data-ui="comment"]').length })`);
        check(s, 'a reply half written as comments are switched off keeps its box; sent, it is refused with its words and focus still there, and why', noReply && why && answer.words === 'Half an answer' && answer.focus && answer.rows === 0, { noReply, why, ...answer });

        // What a settings section has done so far outlives `/me` being asked again.
        await go('/settings/blocked');
        await until(`${ui('settings-blocked')} && ${ui('people-list')}`, 10000);
        await js(`${ui('settings-blocked')}.__kept = true`);
        await streaming();
        const meBefore = sent.filter((r) => r.method === 'GET' && r.url.endsWith('/api/v1/me')).length;
        await switched({});
        let asked = false;
        for (let i = 0; i < 60 && !asked; i++, await sleep(100)) asked = sent.filter((r) => r.method === 'GET' && r.url.endsWith('/api/v1/me')).length > meBefore;
        await sleep(300);
        check(s, 'a settings section that is open isn’t started over when a setting of the site is saved', asked && (await js(`${ui('settings-blocked')}?.__kept === true`)), { asked });
    } finally {
        await api('PUT', SWITCHES, were, admin.token);
    }
}
