// A group's threads in a browser (docs/web-member-threads.md, "Checks"), run by scripts/e2e.mjs with its tools
// (`t`); `E2E_ONLY=threads` runs them alone. The member in the browser owns the group: they make its first channel,
// start a thread, answer at two levels, edit, delete and follow; the other member writes and edits through the API
// from Node, so a change by somebody else is checked with no second sign-in.
//
// No accounts of its own: the browser's session is the owner's, named `me`. The last part (`allThreads`) is
// `/threads`, every group's threads in one list, with the other member answering in them from Node.

export async function threadChecks(t) {
    const { api, go, js, until, key, typeText, clickOn, check, ui, send, sleep, viewport, words, shot, tag, errors, me, other } = t;
    const s = 'threads';
    const q = (selector) => `document.querySelector(${JSON.stringify(selector)})`;
    const count = (selector) => js(`document.querySelectorAll(${JSON.stringify(selector)}).length`);
    const textOf = (selector) => js(`${q(selector)}?.textContent.trim() ?? null`);
    const at = () => js('location.pathname');
    const replies = (n) => new RegExp(`${n === 1 ? 'one' : 'other'} \\{([^{}]*)\\}`).exec(words['web.threads.replies'])[1].replace('#', String(n));
    const channelPane = '[data-ui="channel"]';
    const threadPane = '[data-ui="thread"]';
    const row = (id, within = '') => `${within} [data-ui="thread-message"][data-id="${id}"]`.trim();
    const bodies = (within) => js(`[...document.querySelectorAll('${within} [data-ui="message-body"]')].map((b) => b.textContent.trim())`);
    const write = async (within, text) => {
        await until(q(`${within} [data-ui="writer"] [data-ui="editor-text"]`), 8000);
        await js(`${q(`${within} [data-ui="writer"] [data-ui="editor-text"]`)}.focus()`);
        await typeText(text);
        await key('Enter');
        return until(`[...document.querySelectorAll('${within} [data-ui="message-body"]')].some((b) => b.textContent.trim() === ${JSON.stringify(text)})`, 8000);
    };
    const idOf = (within, text) => js(`[...document.querySelectorAll('${within} [data-ui="thread-message"]')].find((m) => m.querySelector('[data-ui="message-body"]')?.textContent.trim() === ${JSON.stringify(text)})?.dataset.id ?? null`);
    const menu = async (within, value) => {
        await clickOn(`${within} [data-ui="menu-trigger"]`);
        await until(q(`[data-ui="menu-item"]`), 4000);
        const offered = await js(`[...document.querySelectorAll('[data-ui="menu-item"]')].map((e) => e.dataset.value)`);
        if (value) await clickOn(`[data-ui="menu-item"][data-value="${value}"]`);
        else await key('Escape');
        return offered;
    };
    /** What a person sees of the three columns: in the page, and not hidden. */
    const seen = () =>
        js(`Object.fromEntries([...document.querySelectorAll('.threads > section')].map((e) => { const r = e.getBoundingClientRect(); return [e.className.replace('threads-', ''), getComputedStyle(e).visibility === 'visible' && r.width > 0]; }))`);
    const before = errors?.length ?? 0;

    const group = await api('POST', '/groups', { display_name: `Threads ${tag}` }, me.token);
    await api('POST', `/groups/${group.id}/membership`, {}, other.token);

    // ---------- From the group to its first channel ----------
    await viewport(1440, 900);
    await go(`/groups/${group.id}`);
    await until(ui('group-threads'), 8000);
    await clickOn('[data-ui="group-threads"]');
    await until(ui('threads-empty'), 8000);
    check(s, "the group's Threads button leads to its threads, which say there are none yet", (await at()) === `/groups/${group.id}/threads` && (await textOf('[data-ui="threads-empty"] p')) === words['web.threads.none_admin'], await at());
    await clickOn('[data-ui="channel-first"]');
    await until(q('[data-ui="channel-form"] input[name="name"]'), 8000);
    await js(`${q('[data-ui="channel-form"] input[name="name"]')}.focus()`);
    await typeText('General');
    await clickOn('[data-ui="channel-save"]');
    // The dialog too: while it goes, it takes a press beside it for its own.
    await until(`!!${q(`${channelPane} [data-ui="writer"]`)} && !!${ui('channel-empty')} && !${ui('prompt')}`, 8000);
    const general = (await at()).split('/').at(-1);
    check(
        s,
        'a channel made there opens, and is in the list',
        (await at()) === `/groups/${group.id}/threads/${general}` && (await textOf(`[data-ui="channel-link"][data-id="${general}"]`)) === 'General' && (await textOf(`${channelPane} h1`)) === 'General' && (await textOf('[data-ui="channel-empty"]')) === words['web.threads.empty'],
        await at(),
    );

    // ---------- A thread, and replies at two levels ----------
    const question = `Which glue ${tag}`;
    const started = await write(channelPane, question);
    const root = await idOf(channelPane, question);
    check(s, 'Enter starts a thread: it stands at the foot of the channel, with a way to reply', started && (await textOf(`${row(root, channelPane)} [data-ui="message-replies"]`)) === words['web.thread.reply'], root);
    const answer = await api('POST', `/threads/messages/${root}/replies`, { body_html: '<p>Epoxy</p>' }, other.token);
    await clickOn(`${row(root, channelPane)} [data-ui="message-replies"]`);
    await until(q(row(answer.id, threadPane)), 8000);
    const three = await seen();
    check(s, 'its replies open beside the channel, all three columns in view', (await at()) === `/groups/${group.id}/threads/${general}/${root}` && three.channels && three.channel && three.thread, three);
    const heads = await js(`[...document.querySelectorAll('.threads-channel .tpane-head, .threads-thread .tpane-head')].map((e) => Math.round(e.getBoundingClientRect().bottom))`);
    check(s, "the two columns' headers end on one line", heads.length === 2 && heads[0] === heads[1], heads);
    const mine = await write(threadPane, 'Thank you');
    await until(`${q(`${row(root, channelPane)} [data-ui="message-replies"]`)}?.textContent.trim() === ${JSON.stringify(replies(2))}`, 6000);
    check(s, 'a reply shows under the message, and both columns count it', mine && (await textOf(`${row(root, channelPane)} [data-ui="message-replies"]`)) === replies(2) && (await textOf('[data-ui="thread-count"]')) === replies(2), await textOf('[data-ui="thread-count"]'));
    await shot('threads-1440-light');
    await clickOn(`${row(answer.id, threadPane)} [data-ui="message-replies"]`);
    await until(`${q(threadPane)}?.dataset.id === '${answer.id}' && !!${ui('thread-up')}`, 8000);
    const nested = await write(threadPane, 'Which brand?');
    check(s, "a reply's own replies are a thread of their own, in the same channel", nested && (await at()) === `/groups/${group.id}/threads/${general}/${answer.id}` && (await bodies(threadPane)).join('|') === 'Epoxy|Which brand?', await bodies(threadPane));
    await clickOn('[data-ui="thread-up"]');
    await until(`${q(threadPane)}?.dataset.id === '${root}'`, 8000);
    check(s, 'and lead back up to the message it answers', (await at()).endsWith(`/${root}`), await at());

    // ---------- What the viewer may do with each ----------
    const own = await menu(row(root, channelPane));
    const theirs = await menu(row(answer.id, threadPane));
    // The owner of the site may edit and delete anyone's.
    check(s, 'one’s own message can be edited and deleted; anyone else’s can be reported', own.join() === 'edit,delete' && theirs.at(-1) === 'report', { own, theirs });
    await clickOn(`${row(answer.id, threadPane)} [data-ui="react"]`);
    const reacted = await until(`!!${q(`${row(answer.id, threadPane)} [data-ui="react"][aria-pressed="true"]:not([aria-busy="true"])`)}`, 6000);
    const counted = (await api('GET', `/threads/messages/${answer.id}`, undefined, me.token)).message.reactions;
    check(s, 'a reaction to a message counts', reacted && counted === 1, { reacted, counted });

    // ---------- Editing, and an edit made meanwhile ----------
    const reply = await idOf(threadPane, 'Thank you');
    await menu(row(reply, threadPane), 'edit');
    await until(q(`${row(reply, threadPane)} [data-ui="message-edit"] [data-ui="editor-text"]`), 8000);
    await typeText('Many times: ');
    await clickOn(`${row(reply, threadPane)} [data-ui="message-edit-save"]`);
    const edited = await until(`!!${q(`${row(reply, threadPane)} [data-ui="message-edited"]`)} && !${q(`${row(reply, threadPane)} [data-ui="message-edit"]`)}`, 8000);
    check(s, 'an edit takes its place and is marked', edited && (await textOf(`${row(reply, threadPane)} [data-ui="message-body"]`)).includes('Many times'), await textOf(`${row(reply, threadPane)} [data-ui="message-body"]`));
    await menu(row(reply, threadPane), 'edit');
    await until(q(`${row(reply, threadPane)} [data-ui="message-edit"] [data-ui="editor-text"]`), 8000);
    const now = await api('GET', `/threads/messages/${reply}`, undefined, me.token);
    await api('PATCH', `/threads/messages/${reply}`, { expected_revision: now.message.revision, body_html: '<p>From another tab</p>' }, me.token);
    await typeText('Late ');
    await clickOn(`${row(reply, threadPane)} [data-ui="message-edit-save"]`);
    await until(ui('message-edit-error'), 8000);
    const refused = { said: await textOf('[data-ui="message-edit-error"]'), kept: await textOf(`${row(reply, threadPane)} [data-ui="editor-text"]`), saved: (await api('GET', `/threads/messages/${reply}`, undefined, me.token)).message.body_html };
    check(s, 'an edit made on an older text says so, keeps the words and writes nothing', refused.said === words['web.threads.edit_conflict'] && refused.kept.includes('Late') && refused.saved.includes('From another tab'), refused);
    await key('Escape');

    // ---------- Following ----------
    await clickOn('[data-ui="channel-follow"]');
    const follows = await until(`${ui('channel-follow')}?.getAttribute('aria-pressed') === 'true'`, 6000);
    check(s, 'a channel can be followed', follows && (await api('GET', `/threads/channels/${general}`, undefined, me.token)).viewer.following === true, follows);

    // ---------- Deleting ----------
    await menu(row(root, channelPane), 'delete');
    await until(ui('delete-confirm'), 6000);
    await clickOn('[data-ui="delete-confirm"]');
    const place = await until(`!!${q(`${row(root, channelPane)} [data-ui="message-deleted"]`)}`, 8000);
    check(s, 'a deleted message leaves its place while there are replies under it, which stay', place && (await bodies(threadPane)).includes('Epoxy'), await bodies(threadPane));
    const passing = `Passing ${tag}`;
    await write(channelPane, passing);
    const passingId = await idOf(channelPane, passing);
    await menu(row(passingId, channelPane), 'delete');
    await until(ui('delete-confirm'), 6000);
    await clickOn('[data-ui="delete-confirm"]');
    check(s, 'one with no replies leaves the channel', await until(`!${q(row(passingId, channelPane))}`, 8000), passingId);

    // ---------- What others do meanwhile ----------
    await until(`document.querySelector('.live-dot.live')`, 15000);
    const news = `Started elsewhere ${tag}`;
    const theirsToo = await api('POST', `/threads/channels/${general}/messages`, { body_html: `<p>${news}</p>` }, other.token);
    check(s, 'a thread somebody else starts comes into the open channel by itself', await until(q(row(theirsToo.id, channelPane)), 10000), await bodies(channelPane));

    // ---------- Addresses ----------
    await go(`/groups/${group.id}/threads/${general}/${answer.id}`);
    await until(q(row(answer.id, threadPane)), 10000);
    const arrow = () => js(`getComputedStyle(${q('[data-ui="thread-back"]')}).display !== 'none'`);
    check(s, 'beside its channel a thread has no way back and nothing to close it with', (await arrow()) === false && (await count('[data-ui="thread-close"]')) === 0, await arrow());
    await clickOn(`[data-ui="channel-link"][data-id="${general}"]`);
    await until(ui('thread-none'), 6000);
    check(s, "the channel's link leads to it with no thread open, as it was", (await at()) === `/groups/${group.id}/threads/${general}` && (await count(channelPane)) === 1, await at());
    await clickOn('[data-ui="threads-group"]');
    await until(ui('group-header'), 8000);
    check(s, 'and the way back is to the group', (await at()).startsWith(`/groups/${group.id}`) && (await count('[data-ui="threads"]')) === 0, await at());
    await go(`/groups/${group.id}/threads/${general}/1`);
    await until(ui('thread-gone'), 8000);
    check(s, "a message there isn't says so, beside its channel", (await textOf('[data-ui="thread-gone"]')) === words['web.threads.gone'], await textOf('[data-ui="thread-gone"]'));

    // ---------- A phone: one at a time ----------
    await viewport(390, 844);
    await go(`/groups/${group.id}/threads`);
    await until(q(`[data-ui="channel-link"][data-id="${general}"]`), 8000);
    const one = await seen();
    await clickOn(`[data-ui="channel-link"][data-id="${general}"]`);
    await until(q(row(root, channelPane)), 8000);
    const two = await seen();
    const fits = await js(`(() => {
        const box = ${q(`${channelPane} [data-ui="writer"]`)}.getBoundingClientRect();
        const bar = document.querySelector('.tabbar');
        return { wide: document.documentElement.scrollWidth <= innerWidth, foot: Math.abs(innerHeight - box.bottom) <= 1, bar: !bar || getComputedStyle(bar).display === 'none' };
    })()`);
    await shot('threads-channel-390-light');
    await clickOn(`${row(root, channelPane)} [data-ui="message-replies"]`);
    await until(q(row(answer.id, threadPane)), 8000);
    const last = await seen();
    await shot('threads-thread-390-light');
    check(s, 'on a phone the channels, a channel and a thread are shown one at a time', one.channels && !one.channel && !one.thread && !two.channels && two.channel && !two.thread && !last.channels && !last.channel && last.thread, { one, two, last });
    check(s, "and a channel's composer is at the foot of the screen, in the phone bar's place", fits.wide && fits.foot && fits.bar, fits);
    await clickOn('[data-ui="thread-back"]');
    await until(`location.pathname === '/groups/${group.id}/threads/${general}'`, 6000);
    await clickOn('[data-ui="channel-back"]');
    check(s, 'each leads back to the one before it', await until(`location.pathname === '/groups/${group.id}/threads'`, 6000), await at());

    // ---------- Archived ----------
    await viewport(1440, 900);
    await go(`/groups/${group.id}/threads/${general}`);
    await until(ui('channel-edit'), 8000);
    await clickOn('[data-ui="channel-edit"]');
    await until(ui('channel-archive'), 8000);
    await clickOn('[data-ui="channel-archive"]');
    const closed = await until(`!${q(`[data-ui="channels"] > ul [data-id="${general}"]`)}`, 8000);
    await sleep(100);
    check(s, 'an archived channel leaves the list and takes no more messages', closed && (await js(`!${q(`${channelPane} [data-ui="writer"] [data-ui="editor-text"]`)}`)) && (await js(`document.body.innerText.includes(${JSON.stringify(words['problem.channel_archived'])})`)), closed);

    // ---------- A session that ended ----------
    // una-rs sends a guest to sign in first; here the browser still has the cookie of a session that is over.
    await go('/');
    const jar = (await send('Network.getAllCookies')).result.cookies;
    await send('Network.setCookies', { cookies: jar.map((c) => ({ ...c, value: 'not-this-session' })) });
    for (const path of [`/groups/${group.id}/threads`, '/messages', '/settings', '/confirm?token=abc']) {
        await go(path);
        await until(`${ui('members-sign-in')} || ${ui('not-found')}`, 8000);
        const asked = await js(`${ui('members-sign-in')}?.getAttribute('href') ?? null`);
        check(s, `one whose session has ended is asked to sign in at ${path.replace(/[0-9]{6,}/g, '…')}, and comes back`, asked === `/sign-in?next=${encodeURIComponent(path)}`, asked);
    }
    await send('Network.setCookies', { cookies: jar });

    await allThreads(t, { group, general, row, menu, write, q, count, textOf, at });

    const thrown = errors?.slice(before) ?? [];
    check(s, 'nothing was thrown meanwhile', thrown.length === 0, thrown.slice(0, 3));
}

/** `/threads`: every group's threads, with what others write arriving by itself. */
async function allThreads(t, { group, general, row, menu, write, q, count, textOf, at }) {
    const { api, go, js, until, clickOn, key, typeText, check, ui, viewport, words, shot, tag, send, me, other } = t;
    const s = 'threads';
    const pane = '[data-ui="thread"]';
    const entry = (id) => `[data-ui="thread-row"][data-id="${id}"]`;
    const unread = (id) => `!!${q(`${entry(id)}[data-unread] [data-ui="thread-unread"]`)}`;
    const order = () => js(`[...document.querySelectorAll('[data-ui="thread-row"]')].map((e) => e.dataset.id)`);
    const badge = `(${q('.rail a[href="/threads"] .badge')}?.textContent.trim() || '0')`;
    const say = (path, text, who) => api('POST', path, { body_html: `<p>${text}</p>` }, who.token);
    const live = () => until(`document.querySelector('.live-dot.live')`, 15000);
    /** Presses `value` of Display's `name`, and shuts it. */
    const display = async (name, value) => {
        const choice = `[data-ui="list-display"] .list-views-facet[data-name="${name}"] [data-ui="list-views-choice"][data-value="${value}"]`;
        await clickOn('[data-ui="list-display-trigger"]');
        await until(q(choice), 8000);
        await clickOn(choice);
        await until(`${q(choice)}?.getAttribute('aria-pressed') === 'true'`, 8000);
        await key('Escape');
        await until(`!${ui('list-display')}`, 6000);
    };

    // Another group, whose owner is the other member.
    await api('PATCH', `/threads/channels/${general}`, { archived: false }, me.token);
    const club = await api('POST', '/groups', { display_name: `Club ${tag}` }, other.token);
    await api('POST', `/groups/${club.id}/membership`, {}, me.token);
    const lobby = await api('POST', '/threads/channels', { context_id: club.id, slug: 'lobby', name: 'Lobby' }, other.token);
    const mine = await say(`/threads/channels/${general}/messages`, 'Who has a drill?', me);
    const theirs = await say(`/threads/channels/${lobby.id}/messages`, 'The hall is booked', other);
    await api('POST', '/threads/read', undefined, me.token);

    // ---------- The list ----------
    await viewport(1440, 900);
    await go('/');
    await until(q('.rail a[href="/threads"]'), 8000);
    await clickOn('.rail a[href="/threads"]');
    await until(q(entry(mine.id)), 10000);
    await live();
    const first = await order();
    check(s, 'the menu leads to the threads of every group in one list, the newest first, with none opened by itself', first.indexOf(theirs.id) === 0 && first.indexOf(mine.id) === 1 && (await at()) === '/threads' && !!(await js(`!!${ui('thread-none')}`)), first);
    check(s, 'each says its group and channel', (await textOf(`${entry(theirs.id)} [data-ui="thread-row-place"]`)) === `Club ${tag} · Lobby`, await textOf(`${entry(theirs.id)} [data-ui="thread-row-place"]`));

    // ---------- What others write arrives by itself ----------
    const reply = await say(`/threads/messages/${mine.id}/replies`, 'I have one', other);
    const rose = await until(`document.querySelector('[data-ui="thread-row"]')?.dataset.id === '${mine.id}' && ${unread(mine.id)}`, 10000);
    check(s, 'a thread somebody answers goes to the top with an unread mark, and says what they wrote', rose && (await textOf(`${entry(mine.id)} [data-ui="thread-row-latest"]`)).endsWith('I have one'), await order());
    check(s, 'the menu counts it', await until(`${badge} === '1'`, 6000), await js(badge));
    await shot('threads-all-1440-light');

    // ---------- Reading ----------
    await clickOn(`${entry(mine.id)} a`);
    await until(q(row(reply.id, pane)), 8000);
    check(s, 'it opens beside the list and is read: its mark and the count go', (await at()) === `/threads/${mine.id}` && (await until(`!(${unread(mine.id)}) && ${badge} === '0'`, 8000)), { at: await at(), badge: await js(badge) });
    // For how long the menu counts a reply that is being read as it comes, sampled every frame.
    await js(`(() => { window.__counted = 0; let was = performance.now(); const look = (now) => { if (${badge} !== '0') __counted += now - was; was = now; requestAnimationFrame(look); }; requestAnimationFrame(look); })()`);
    const second = await say(`/threads/messages/${mine.id}/replies`, 'With two batteries', other);
    check(s, 'a reply comes into the open thread by itself', await until(q(row(second.id, pane)), 10000), second.id);
    const seen = await until(`(async () => (await (await fetch('/api/v1/threads?filter=unread')).json()).items.length === 0)()`, 8000);
    await t.sleep(500);
    const counted = await js('Math.round(__counted)');
    check(s, 'and is read as it comes, with no mark and nothing counted for longer than a blink', seen && counted < 100 && (await js(`!(${unread(mine.id)}) && ${badge} === '0'`)), { counted, badge: await js(badge) });
    const now = await api('GET', `/threads/messages/${second.id}`, undefined, other.token);
    await api('PATCH', `/threads/messages/${second.id}`, { expected_revision: now.message.revision, body_html: '<p>With three batteries</p>' }, other.token);
    check(s, 'an edit made elsewhere shows', await until(`${q(`${row(second.id, pane)} [data-ui="message-body"]`)}?.textContent.trim() === 'With three batteries'`, 10000), await textOf(`${row(second.id, pane)} [data-ui="message-body"]`));
    await api('DELETE', `/threads/messages/${second.id}`, undefined, other.token);
    check(s, 'and a message deleted elsewhere goes', await until(`!${q(row(second.id, pane))}`, 10000), second.id);
    await write(pane, 'Bring it on Friday');
    check(s, "the row says one's own answer as one's own", await until(`${q(`${entry(mine.id)} [data-ui="thread-row-latest"]`)}?.textContent.trim() === ${JSON.stringify(words['web.messages.excerpt.you'].replace('{text}', 'Bring it on Friday'))}`, 8000), await textOf(`${entry(mine.id)} [data-ui="thread-row-latest"]`));
    await shot('threads-all-open-1440-light');

    // ---------- Deeper replies, and the thread they are in ----------
    await clickOn(`${row(reply.id, pane)} [data-ui="message-replies"]`);
    await until(`${q(pane)}?.dataset.id === '${reply.id}'`, 8000);
    check(s, "a reply's own thread opens there too, its row still the one marked open", (await at()) === `/threads/${reply.id}` && (await count(`${entry(mine.id)} a[aria-current="page"]`)) === 1, await at());
    await clickOn('[data-ui="thread-up"]');
    await until(`${q(pane)}?.dataset.id === '${mine.id}'`, 8000);
    await clickOn('[data-ui="thread-channel"]');
    check(s, 'its heading leads to it in its channel', await until(`location.pathname === '/groups/${group.id}/threads/${general}/${mine.id}'`, 8000), await at());

    // ---------- Filters ----------
    await say(`/threads/messages/${mine.id}/replies`, 'Friday it is', other);
    await go('/threads?filter=unread');
    await until(unread(mine.id), 8000);
    const only = await order();
    await clickOn(`${entry(mine.id)} a`);
    await until(`location.pathname === '/threads/${mine.id}' && !(${unread(mine.id)})`, 8000);
    await t.sleep(600);
    check(s, 'Unread has the unread ones alone, and one opened from it stays in it, read', only.join() === mine.id && (await order()).join() === mine.id && (await js('location.search')) === '?filter=unread', { only, now: await order() });
    await clickOn('[data-ui="threads-filters"] [data-filter="following"]');
    await until(`location.search === '?filter=following' && !!${q(entry(mine.id))}`, 8000);
    const followed = await order();
    check(s, "Following has the threads the viewer follows, their own among them, and not somebody else's", followed.includes(mine.id) && !followed.includes(theirs.id), followed);
    await clickOn('[data-ui="threads-filters"] [data-filter="all"]');
    await until(q(entry(theirs.id)), 8000);
    const line = await js(`({ first: !!${q('.tall-filters > :first-child [data-ui="list-display-trigger"]')}, count: ${ui('list-display-count')}?.textContent ?? null, all: !!${ui('threads-read-all')}, buttons: [...document.querySelectorAll('.threads-head .page-head-actions > *')].map((e) => e.dataset.ui + (e.matches('.button.icon.small:not(.primary):not(.ghost)') && !e.textContent.trim() ? '' : ' worded')).join() })`);
    check(s, 'the head has Search and New thread as plain icons, and the line under it starts with Display', line.buttons === 'threads-search,thread-new' && line.first && line.count === null && !line.all, line);
    await display('group', club.id);
    const inClub = await until(`location.search === '?group=${club.id}' && document.querySelectorAll('[data-ui="thread-row"]').length === 1`, 8000);
    const marked = await js(`${ui('list-display-count')}?.textContent ?? null`);
    check(s, "one group's threads can be shown alone, which Display counts", inClub && (await order()).join() === theirs.id && marked === '1', { order: await order(), marked });
    await clickOn('[data-ui="list-display-trigger"]');
    await until(ui('list-views-reset'), 8000);
    await t.sleep(400);
    const foot = await js(`[...document.querySelectorAll('[data-ui="list-views-foot"] button')].map((e) => e.dataset.ui).join()`);
    await shot('threads-display-1440-light');
    await clickOn('[data-ui="list-views-reset"]');
    check(s, 'and Reset, all there is to do with it, brings every group back', foot === 'list-views-reset' && (await until(`location.search === '' && !!${q(entry(mine.id))} && !${ui('list-display-count')}`, 8000)), { foot, now: await js('location.search') });
    await key('Escape');
    await until(`!${ui('list-display')}`, 6000);

    // ---------- Search ----------
    await clickOn('[data-ui="threads-search"]');
    await until(`document.activeElement?.dataset.ui === 'list-search-field'`, 6000);
    await typeText('have');
    const narrowed = await until(`location.search === '?q=have' && document.querySelectorAll('[data-ui="thread-row"]').length === 1`, 8000);
    const why = await textOf(`${entry(mine.id)} [data-ui="thread-row-latest"]`);
    check(s, 'Search narrows the list as it is typed, and a thread found by a reply shows that reply', narrowed && (await order()).join() === mine.id && why.endsWith('I have one'), { order: await order(), why });
    const spoken = await until(`${ui('list-search-status')}?.textContent.trim() === ${JSON.stringify(words['web.lists.search.found'].replace('{count}', '1'))}`, 4000);
    check(s, 'a screen reader is told how many', spoken, await textOf('[data-ui="list-search-status"]'));
    await shot('threads-search-1440-light');
    await clickOn(`${entry(mine.id)} a`);
    const beside = await until(`location.pathname === '/threads/${mine.id}' && location.search === '?q=have' && !!${q(pane)}`, 8000);
    check(s, 'a thread opened from it leaves the search as it was', beside && (await order()).join() === mine.id && (await js(`${ui('list-search-field')}.value`)) === 'have', await js('location.href'));
    await js(`${ui('list-search-field')}.select()`);
    await typeText('zzqx');
    const none = await until(`document.querySelectorAll('[data-ui="thread-row"]').length === 0 && document.querySelector('.threads-channels').textContent.includes('zzqx')`, 8000);
    check(s, 'where nothing has the words the list says so, with the thread still open', none && !!(await js(`!!${q(pane)}`)), await textOf('.threads-channels'));
    await key('Escape');
    const shut = await until(`location.search === '' && !!${q(entry(theirs.id))} && document.activeElement?.dataset.ui === 'threads-search'`, 8000);
    check(s, 'Escape ends it, with the focus on its button again', shut, await js(`[location.search, document.activeElement?.dataset.ui].join()`));
    await go(`/threads?q=booked&group=${club.id}`);
    check(s, 'an address with words in it opens with them', (await until(q(entry(theirs.id)), 8000)) && (await js(`${ui('list-search-field')}?.value`)) === 'booked' && (await order()).join() === theirs.id, await order());
    await go(`/threads?group=${club.id}`);
    await until(q(entry(theirs.id)), 8000);

    // ---------- A new thread, from the list ----------
    const field = (name) => `[data-ui="thread-new-${name}"]`;
    const picked = async () => js(`['group', 'channel'].map((f) => { const e = document.querySelector('[data-ui="thread-new-' + f + '"]'); return e.disabled ? 'disabled' : e.value; }).join()`);
    const pick = async (name, value) => {
        await until(`!!document.querySelector('${field(name)} option[value="${value}"]')`, 8000);
        await js(`(() => { const e = ${q(field(name))}; e.value = '${value}'; e.dispatchEvent(new Event('change', { bubbles: true })); })()`);
    };
    const board = await api('POST', '/threads/channels', { context_id: club.id, slug: 'board', name: 'Board', starters: 'admins' }, other.token);
    await clickOn('[data-ui="thread-new"]');
    await until(`location.pathname === '/threads/new' && ${q(field('channel'))}?.value === '${lobby.id}'`, 8000);
    const offered = await js(`[...document.querySelectorAll('${field('channel')} option')].map((o) => o.value + (o.disabled ? ' disabled' : '')).join()`);
    check(s, "New thread has the group the list shows chosen, and the one channel of it where the viewer may start one", (await picked()) === `${club.id},${lobby.id}` && (await js('location.search')) === `?group=${club.id}` && offered.includes(`${board.id} disabled`), { picked: await picked(), offered });
    await shot('threads-new-1440-light');
    await go('/threads/new');
    await until(`!!document.querySelector('${field('group')} option[value="${group.id}"]')`, 8000);
    const nothing = await picked();
    const hall = `A new one ${tag}`;
    await write('[data-ui="thread-new-pane"]', hall);
    const asked = await js(`[document.activeElement?.dataset.ui, ${q('[data-ui="thread-new-error"]')}?.textContent.trim()].join('|')`);
    check(s, 'from every group none is chosen, and sending asks which', nothing === ',disabled' && asked === `thread-new-group|${words['web.threads.new.group_required']}`, { nothing, asked });
    await pick('group', group.id);
    await pick('channel', general);
    await until(`${q(field('channel'))}.value === '${general}'`, 6000);
    const kept = await textOf('[data-ui="thread-new-pane"] [data-ui="editor-text"]');
    await js(`${q('[data-ui="thread-new-pane"] [data-ui="editor-text"]')}.focus()`);
    await t.key('Enter');
    const started = await until(`/^\\/threads\\/\\d+$/.test(location.pathname) && ${q('[data-ui="thread"] [data-ui="message-body"]')}?.textContent.trim() === ${JSON.stringify(hall)}`, 10000);
    const startedId = (await at()).split('/').at(-1);
    check(s, 'what was written stays while they are chosen; once sent the thread is open in the place of the form, and first in the list', kept === hall && started && (await until(`document.querySelector('[data-ui="thread-row"]')?.dataset.id === '${startedId}'`, 8000)), { kept, started, order: await order() });
    await api('DELETE', `/threads/messages/${startedId}`, undefined, me.token);

    // ---------- How the list is drawn, and how wide ----------
    await go('/threads');
    await until(q(entry(mine.id)), 8000);
    const drawn = () => js(`({ view: document.querySelector('.tall').dataset.view, latest: document.querySelectorAll('[data-ui="thread-row-latest"]').length, height: ${q(`${entry(mine.id)} a`)}.getBoundingClientRect().height, kept: localStorage.getItem('una.threads.view') })`);
    const long = await drawn();
    await display('view', 'compact');
    await until(`document.querySelector('.tall').dataset.view === 'compact'`, 6000);
    const short = await drawn();
    await shot('threads-all-compact-1440-light');
    await go('/threads');
    await until(q(entry(mine.id)), 8000);
    const again = await drawn();
    check(s, 'the compact view leaves the latest reply out, its rows still a finger high, and this browser keeps it', long.view === 'extended' && long.latest > 1 && short.latest === 0 && short.height >= 44 && short.height < long.height && again.view === 'compact' && again.kept === 'compact', { long, short, again });
    await display('view', 'extended');
    await until(`document.querySelector('.tall').dataset.view === 'extended'`, 6000);
    // The view's crossfade over: a press while it runs ends it, and holds nothing.
    await t.sleep(450);

    const edge = (side) => `.threads-edge[data-at="${side}"]`;
    const columnsOf = () => js(`Object.fromEntries([...document.querySelectorAll('.threads > section')].map((e) => [e.className.replace('threads-', ''), Math.round(e.getBoundingClientRect().width)]))`);
    const drag = async (side, by) => {
        await until(q(edge(side)), 8000);
        const [x, y] = await js(`(() => { const r = ${q(edge(side))}.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
        const mouse = (type, to, more = {}) => send('Input.dispatchMouseEvent', { type, x: to, y, ...more });
        await mouse('mouseMoved', x);
        await mouse('mousePressed', x, { button: 'left', buttons: 1, clickCount: 1 });
        for (const to of [x + by / 2, x + by]) await mouse('mouseMoved', to, { button: 'left', buttons: 1 });
        await mouse('mouseReleased', x + by, { button: 'left', clickCount: 1 });
        await t.sleep(60);
        return columnsOf();
    };
    const usual = await columnsOf();
    const wider = await drag('start', 60);
    await go('/threads');
    await until(q(entry(mine.id)), 8000);
    const held = await columnsOf();
    const most = await drag('start', 900);
    const least = await drag('start', -900);
    check(s, 'the edge beside the list sets its width, from 240 to 480 px, which this browser keeps', usual.channels === 360 && wider.channels === 420 && held.channels === 420 && most.channels === 480 && least.channels === 240, { usual, wider, held, most, least });
    await go(`/groups/${group.id}/threads/${general}/${mine.id}`);
    await until(q(row(mine.id, pane)), 8000);
    const three = await columnsOf();
    const first2 = await drag('start', 50);
    const third = await drag('end', -60);
    const full = await drag('end', -900);
    check(s, "a group's channels and its open thread have edges too, and the channel between them keeps its room", three.channels === 220 && first2.channels === 270 && third.thread === three.thread + 60 && full.channel >= 320, { three, first2, third, full });
    await js(`['list', 'channels', 'thread'].forEach((c) => (localStorage.removeItem('una.threads.' + c), document.documentElement.style.removeProperty('--threads-' + c)))`);
    await viewport(800, 900);
    await go(`/groups/${group.id}/threads/${general}/${mine.id}`);
    await until(q(row(mine.id, pane)), 8000);
    const narrow = await js(`({ back: getComputedStyle(${q('[data-ui="thread-back"]')}).display !== 'none', edges: [...document.querySelectorAll('.threads-edge')].filter((e) => getComputedStyle(e).display !== 'none').map((e) => e.dataset.at).join() })`);
    check(s, 'where the thread stands in its channel’s place it leads back to it, and has no edge', narrow.back && narrow.edges === 'start', narrow);
    await viewport(1440, 900);

    // ---------- All read ----------
    await say(`/threads/messages/${mine.id}/replies`, 'See you there', other);
    await go('/threads?filter=unread');
    await until(unread(mine.id), 8000);
    await clickOn('[data-ui="threads-read-all"]');
    check(s, 'under Unread all can be marked as read at once', await until(`document.querySelectorAll('[data-ui="thread-unread"]').length === 0 && ${badge} === '0' && ${ui('threads-read-all')}?.getAttribute('aria-disabled') === 'true'`, 8000), await js(badge));

    // ---------- Acting as another profile ----------
    const whose = (await api('GET', '/me', undefined, me.token)).active_profile_id;
    const firm = await api('POST', '/profiles', { kind: 'organization', display_name: `Threads Co ${tag}` }, me.token);
    const actAs = async (name) => {
        await clickOn('.rail-foot [data-ui="menu-trigger"]');
        const option = `[...document.querySelectorAll('[role^="menuitem"]')].find((e) => e.textContent.includes(${JSON.stringify(name)}))`;
        await until(option, 6000);
        await js(`${option}.click()`);
    };
    await go('/threads');
    await until(q(entry(mine.id)), 8000);
    await actAs(firm.display_name);
    const asFirm = await until(`document.querySelectorAll('[data-ui="thread-row"]').length === 0 && document.querySelector('.threads-channels')?.textContent.includes(${JSON.stringify(words['web.threads.all.empty.all'])})`, 12000);
    await actAs((await api('GET', `/profiles/${whose}`, undefined, me.token)).display_name);
    check(s, "acting as another profile shows that one's threads, and none of the first's", asFirm && (await until(q(entry(mine.id)), 12000)), { asFirm, back: await order() });
    await api('DELETE', `/profiles/${firm.id}`, undefined, me.token);

    // ---------- One that isn't there, a phone, and leaving a group ----------
    await go('/threads/1');
    await until(ui('thread-gone'), 8000);
    check(s, "a message that isn't there says so beside the list", (await textOf('[data-ui="thread-gone"]')) === words['web.threads.gone'] && (await count('[data-ui="thread-row"]')) > 1, await textOf('[data-ui="thread-gone"]'));
    await viewport(390, 844);
    await go('/threads');
    await until(q(entry(mine.id)), 8000);
    const shown = () => js(`['channels', 'thread'].filter((c) => { const e = document.querySelector('.threads-' + c); return getComputedStyle(e).visibility === 'visible' && e.getBoundingClientRect().width > 0; }).join()`);
    const list = await shown();
    const wide = await js('document.documentElement.scrollWidth <= innerWidth');
    await shot('threads-all-390-light');
    await clickOn(`${entry(mine.id)} a`);
    await until(q(row(reply.id, pane)), 8000);
    const open = await shown();
    await clickOn('[data-ui="thread-back"]');
    check(s, 'on a phone the list and a thread are shown one at a time', wide && list === 'channels' && open === 'thread' && (await until(`location.pathname === '/threads'`, 6000)), { wide, list, open });
    await viewport(1440, 900);
    await go('/threads');
    await until(q(entry(theirs.id)), 8000);
    await live();
    await api('DELETE', `/groups/${club.id}/membership`, undefined, me.token);
    check(s, "a group's threads go from the list when its member leaves", await until(`!${q(entry(theirs.id))}`, 10000), await order());
}
