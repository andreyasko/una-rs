// Stage 4h's and 4i's browser checks (docs/web-member-messenger.md, "Checks"), run by scripts/e2e.mjs with its
// tools (`t`); `E2E_ONLY=messages` runs them alone. The member in the browser writes to the other member from their
// profile, talks with them, and opens a group's and an event's chat; then (4i) reports, saves, searches, filters by
// mentions, and keeps the group in its details; the other side writes, reacts, reads and
// types through the API from Node with its own session (its token), so delivery by the stream is checked with no
// second browser and no sign-in more. The writer is the third in a group conversation and owns the group whose
// posts are its admins'.
//
// No accounts of its own (una-rs takes ten sign-ups an hour from one address, and the run is at that), and no
// sign-in: the browser's session is the owner's, named `me`.

import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const PNG = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==', 'base64');

export async function messagesChecks(t) {
    const { api, go, js, until, key, typeText, clickOn, check, ui, send, sleep, viewport, sent, words, focused, shot, tag, alone, errors, me, other, writer, admin, confirmed, stand } = t;
    const s = 'messages';
    const q = (selector) => `document.querySelector(${JSON.stringify(selector)})`;
    const count = (selector) => js(`document.querySelectorAll(${JSON.stringify(selector)}).length`);
    const textOf = (selector) => js(`${q(selector)}?.textContent.trim() ?? null`);
    const fill = (k, args = {}) => words[k].replace(/\{(\w+)\}/g, (_, a) => args[a] ?? `{${a}}`);
    const plural = (k, n, args = {}) => {
        const m = words[k];
        const form = new RegExp(`${n === 1 ? 'one' : 'other'} \\{((?:[^{}]|\\{[^{}]*\\})*)\\}`).exec(m);
        return (form ? form[1].replace('#', String(n)) : m).replace(/\{(\w+)\}/g, (_, a) => args[a] ?? `{${a}}`);
    };
    const asked = (pattern, from = 0) => sent.slice(from).filter((r) => pattern.test(r.url));
    const intercept = async (patterns, act) => {
        const restore = alone('Fetch.requestPaused', act);
        await send('Fetch.enable', { patterns });
        return async () => {
            await send('Fetch.disable');
            restore();
        };
    };
    const go_on = (p) => void send('Fetch.continueRequest', { requestId: p.requestId });
    const thread = '[data-ui="thread"]';
    const bodies = () => js(`[...document.querySelectorAll('${thread} [data-ui="message"] [data-ui="message-body"]')].map((b) => b.textContent.trim())`);
    const messageWith = (text) => `[...document.querySelectorAll('${thread} [data-ui="message"]')].find((m) => m.querySelector('[data-ui="message-body"]')?.textContent.includes(${JSON.stringify(text)}))`;
    const typeInEditor = async (text, root = thread) => {
        await js(`${q(`${root} [data-ui="writer"] [data-ui="editor-text"]`)}.focus()`);
        await typeText(text);
    };
    const say = async (text) => {
        await typeInEditor(text);
        await key('Enter');
        return until(`${messageWith(text)}`, 8000);
    };
    const theirs = (path, body) => api('POST', path, body, other.token);

    const ids = {
        me: (await api('GET', '/me', undefined, me.token)).active_profile_id,
        other: (await api('GET', '/me', undefined, other.token)).active_profile_id,
        writer: (await api('GET', '/me', undefined, writer.token)).active_profile_id,
    };
    const otherName = (await api('GET', `/profiles/${ids.other}`, undefined, me.token)).display_name;

    // ---------- The rail ----------
    await viewport(1280, 800);
    await go('/');
    await until(`document.querySelector('[data-ui="rail"] a[href="/messages"]')`, 8000);
    const railItem = await js(`(() => { const a = document.querySelector('[data-ui="rail"] a[href="/messages"]'); return a ? a.querySelector('.nav-label')?.textContent ?? a.textContent.trim() : null; })()`);
    check(s, 'the rail has Messages for a member, after Home, leading to /messages', railItem === words['menu.messages'], railItem);

    // ---------- A new conversation with no one chosen yet, on a phone ----------
    await viewport(390, 844);
    await go('/messages/new');
    await until(q('[data-ui="new-conversation"] [data-ui="editor-text"]'), 8000);
    const box = await js(`(() => {
        const r = ${q('[data-ui="new-conversation"] [data-ui="editor-text"]')}.getBoundingClientRect();
        const on = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2);
        const bar = document.querySelector('.tabbar');
        return { on: !!on?.closest('[data-ui="writer"]'), under: on?.closest('.tabbar') ? 'the tab bar' : null, bottom: r.bottom <= innerHeight, bar: !!bar && getComputedStyle(bar).display !== 'none' };
    })()`);
    check(s, "on a phone the first message's box takes the tab bar's place, as a conversation's does", box.on && box.bottom && !box.bar, box);
    await typeInEditor(`To no one ${tag}`, '[data-ui="new-conversation"]');
    await js(`${ui('writer-send')}.click()`);
    await until(ui('new-error'), 8000);
    const lacks = await textOf('[data-ui="new-error"]');
    await typeText(otherName);
    await until(q(`[data-ui="new-found"] [data-id="${ids.other}"]`), 8000);
    await clickOn(`[data-ui="new-found"] [data-id="${ids.other}"]`);
    await until(q(`[data-ui="new-chip"][data-id="${ids.other}"]`), 8000);
    await sleep(100);
    check(s, 'sent to no one it says to choose someone, with the To field focused; choosing one takes that away', lacks === words['web.messages.to_required'] && !(await js(`!!${ui('new-error')}`)), { lacks, now: await textOf('[data-ui="new-error"]') });
    await viewport(1280, 800);

    // ---------- A profile's Message, the first message making the conversation ----------
    await go(`/profiles/${ids.other}`);
    await until(ui('profile-message'), 8000);
    const messageHref = await js(`${ui('profile-message')}.getAttribute('href')`);
    check(s, "a profile's Message leads to a new conversation with them", messageHref === `/messages/new?to=${ids.other}`, messageHref);
    let mark = sent.length;
    await clickOn('[data-ui="profile-message"]');
    await until(`${q(`[data-ui="new-chip"][data-id="${ids.other}"]`)}`, 8000);
    const looked = asked(/\/api\/v1\/conversations\/direct\//, mark).length;
    const before = await api('GET', `/conversations/direct/${ids.other}`, undefined, me.token).then(
        () => 'found',
        (e) => e.message,
    );
    check(s, '/messages/new?to= asks for the direct conversation, finds none and makes none; the person is chosen', looked === 1 && /404/.test(before) && (await js(`location.pathname`)) === '/messages/new', { looked, before });
    const first = `Hello from the check ${tag}`;
    await typeInEditor(first, '[data-ui="new-conversation"]');
    await key('Enter');
    const made = await until(`/^\\/messages\\/\\d+$/.test(location.pathname) && ${messageWith(first)}`, 10000);
    const cid = await js(`location.pathname.split('/')[2]`);
    const direct = await api('GET', `/conversations/direct/${ids.other}`, undefined, me.token);
    check(s, 'Enter sends the first message, which makes the conversation; the address is the conversation’s now', made && direct.id === cid && (await count(`${thread} [data-ui="message"]`)) === 1, { cid, direct: direct.id });
    // Message again lands in it.
    await go(`/profiles/${ids.other}`);
    await until(ui('profile-message'), 8000);
    await clickOn('[data-ui="profile-message"]');
    const again = await until(`location.pathname === '/messages/${cid}' && ${messageWith(first)}`, 8000);
    check(s, "Message again goes to the conversation the two have, not a new one", again, await js('location.pathname'));

    // A group conversation of three, to see rows move.
    const crew = await api('POST', '/conversations', { member_ids: [ids.other, ids.writer], title: `Crew ${tag}`, text: 'Welcome' }, me.token);

    // ---------- A message from the other side, live ----------
    await go(`/messages/${cid}`);
    await until(`${messageWith(first)}`, 8000);
    await js(`${q(`${thread} [data-ui="editor-text"]`)}.focus()`);
    // The inbox beside it is read once more when the page's stream opens: that isn't the message's doing.
    await until(`performance.getEntriesByName('una-realtime-live').length > 0`, 15_000);
    await sleep(300);
    mark = sent.length;
    const reply = `Are you in? ${tag}`;
    const replied = await theirs(`/conversations/${cid}/messages`, { text: reply });
    const arrived = await until(`${messageWith(reply)}`, 8000);
    await sleep(400);
    const heard = sent.slice(mark).filter((r) => r.method === 'GET' && r.url.includes('/api/v1/')).map((r) => new URL(r.url).pathname + new URL(r.url).search);
    // The page reads the member, the branding and the menus again, the three together and up to two seconds late, when
    // its stream opens again or a setting was saved (realtime.ts's `reconfigure`). That isn't the message's doing either:
    // it is left out, and said, with what the stream did on this page.
    const site = ['/api/v1/me', '/api/v1/branding', '/api/v1/layout/navigation'];
    const reconfigured = site.every((u) => heard.includes(u));
    if (reconfigured) console.log('the page read the site again meanwhile:', await js(`performance.getEntriesByType('mark').filter((m) => /^una-(sync|realtime)/.test(m.name)).map((m) => m.name + '@' + Math.round(m.startTime)).join(' ')`));
    const gets = reconfigured ? heard.filter((u) => !site.includes(u)) : heard;
    check(s, "the other side's message arrives with no request but listMessages from the newest shown", arrived && gets.length >= 1 && gets.every((u) => /^\/api\/v1\/conversations\/\d+\/messages\?.*from=\d+.*order=newer/.test(u)), gets);
    const said = await textOf('[data-ui="thread-said"]');
    check(s, 'and is said once in the live region, by name', said === fill('web.messages.new_from', { name: otherName }), said);
    // The inbox is redrawn by its own answer, not the thread's.
    await until(`document.querySelector('[data-ui="conversation-row"]')?.dataset.id === '${cid}'`, 8000);
    const top = await js(`document.querySelector('[data-ui="conversation-row"]')?.dataset.id`);
    check(s, 'its row moves to the top of the inbox beside it', top === cid, { top, crew: crew.id });
    await sleep(1200);
    const reads = asked(new RegExp(`/conversations/${cid}/read$`), mark).filter((r) => r.method === 'POST');
    check(s, 'read in view, tab shown, window focused: the read marker is posted for it', reads.length >= 1, reads.length);

    // ---------- Unread: the row, the rail's count, the tab's title; opening at the first unread ----------
    await go('/messages');
    await until(`${ui('messenger-empty')} && document.querySelector('[data-ui="conversation-row"]')`, 8000);
    const titleCount = () => js(`Number(/^\\((\\d+)\\)/.exec(document.title)?.[1] ?? 0)`);
    // A loaded page's badges are 0 until the socket's hello brings them: read the title once it counts what the server does.
    const { badges } = await api('POST', '/sync', {}, me.token);
    const counted = (badges.notifications ?? 0) + (badges.messages ?? 0);
    await until(`Number(/^\\((\\d+)\\)/.exec(document.title)?.[1] ?? 0) === ${counted}`, 8000);
    const titleBefore = await titleCount();
    const unread1 = `First unread ${tag}`;
    const u1 = await theirs(`/conversations/${cid}/messages`, { text: unread1 });
    await theirs(`/conversations/${cid}/messages`, { text: `Second unread ${tag}` });
    const rowCount = await until(`${q(`[data-ui="conversation-row"][data-id="${cid}"] [data-ui="conversation-unread"]`)}?.textContent === '2'`, 8000);
    const railCount = await until(`document.querySelector('[data-ui="rail"] a[href="/messages"] [data-ui="nav-count"]')?.textContent === '1'`, 4000);
    const titleAfter = await titleCount();
    check(s, "with nothing chosen the pane is empty and nothing is read; the row says 2, the rail's Messages 1 conversation, and the tab's title leads with it", rowCount && railCount && titleAfter === titleBefore + 1, { titleBefore, titleAfter });
    await clickOn(`[data-ui="conversation-row"][data-id="${cid}"] a`);
    await until(`${q(`${thread}[data-id="${cid}"][data-phase="ready"]`)} && ${ui('new-line')}`, 8000);
    const line = await js(`(() => { const l = ${ui('new-line')}; const next = l.parentElement.querySelector('[data-ui="message"]'); return { text: l.textContent.trim(), next: next?.dataset.id }; })()`);
    check(s, 'it opens at the first unread, the "new messages" line above it', line.next === u1.id && line.text === plural('web.messages.new_line', 2), line);
    const cleared = await until(`!${q(`[data-ui="conversation-row"][data-id="${cid}"] [data-ui="conversation-unread"]`)} && !document.querySelector('[data-ui="rail"] a[href="/messages"] [data-ui="nav-count"]')`, 6000);
    check(s, 'read, the row and the rail lose their counts at once', cleared, await titleCount());

    // The read marker waits while the tab is hidden.
    await js(`Object.defineProperty(document, 'visibilityState', { value: 'hidden', configurable: true }); document.dispatchEvent(new Event('visibilitychange'))`);
    mark = sent.length;
    const hidden = await theirs(`/conversations/${cid}/messages`, { text: `While hidden ${tag}` });
    await until(`${messageWith(`While hidden ${tag}`)}`, 8000);
    await sleep(1500);
    const whileHidden = asked(new RegExp(`/conversations/${cid}/read$`), mark).length;
    await js(`delete document.visibilityState; document.dispatchEvent(new Event('visibilitychange'))`);
    await sleep(1500);
    const afterShown = asked(new RegExp(`/conversations/${cid}/read$`), mark).filter((r) => r.method === 'POST').length;
    check(s, 'a hidden tab posts no read marker; shown again, it does', whileHidden === 0 && afterShown === 1, { whileHidden, afterShown, hidden: hidden.id });

    // ---------- Enter and the Send button ----------
    await say(`By Enter ${tag}`);
    await typeInEditor(`By the button ${tag}`);
    await clickOn(`${thread} [data-ui="writer-send"]`);
    const byButton = await until(`${messageWith(`By the button ${tag}`)}`, 8000);
    const editorEmpty = await js(`${q(`${thread} [data-ui="editor-text"]`)}.textContent === ''`);
    check(s, 'Enter and Send each send once, and the field empties', byButton && editorEmpty && (await js(`[...document.querySelectorAll('${thread} [data-ui="message-body"]')].filter((b) => b.textContent.includes('By Enter ${tag}')).length`)) === 1, await bodies());

    // ---------- A lost answer is sent again with the same key, and shown once ----------
    // The first answer is dropped after the server wrote the message; the interception ends with it, so the
    // retry goes through untouched.
    let dropped = 0;
    let stop = await intercept([{ urlPattern: `*/api/v1/conversations/${cid}/messages`, requestStage: 'Response' }], (p) => {
        if (p.request.method === 'POST' && dropped++ === 0) void send('Fetch.failRequest', { requestId: p.requestId, errorReason: 'ConnectionReset' });
        // A response held at its stage goes on as it came.
        else void send('Fetch.continueResponse', { requestId: p.requestId }).then((r) => r.error && go_on(p));
    });
    mark = sent.length;
    const lostText = `Lost on the way ${tag}`;
    const saidLost = await say(lostText);
    await sleep(800);
    await stop();
    const posts = sent.slice(mark).filter((r) => r.method === 'POST' && r.url.endsWith(`/conversations/${cid}/messages`));
    const keys = new Set(posts.map((r) => r.headers['idempotency-key'] ?? r.headers['Idempotency-Key']));
    const stored = (await api('GET', `/conversations/${cid}/messages?limit=10`, undefined, me.token)).items.filter((m) => m.text.includes(lostText)).length;
    const shownOnce = await js(`[...document.querySelectorAll('${thread} [data-ui="message-body"]')].filter((b) => b.textContent.includes(${JSON.stringify(lostText)})).length`);
    const lostDebug = await js(`({ pending: [...document.querySelectorAll('[data-ui="message-pending"]')].map((p) => p.dataset.state + ':' + p.textContent.slice(0, 80)), statuses: performance.getEntriesByType('resource').filter((r) => r.name.endsWith('/conversations/${cid}/messages')).map((r) => r.responseStatus) })`);
    check(s, 'a lost answer: sent again with the same Idempotency-Key, stored once and shown once', dropped >= 1 && posts.length === 2 && keys.size === 1 && stored === 1 && shownOnce === 1 && (await count('[data-ui="message-pending"]')) === 0, { posts: posts.length, keys: keys.size, stored, shownOnce, saidLost, ...lostDebug, errors: errors.slice(-3) });

    // Lost every time: "Not sent" and Try again, with the same key.
    let failed = 0;
    stop = await intercept([{ urlPattern: `*/api/v1/conversations/${cid}/messages` }], (p) => (p.request.method === 'POST' ? (failed++, void send('Fetch.failRequest', { requestId: p.requestId, errorReason: 'InternetDisconnected' })) : go_on(p)));
    mark = sent.length;
    const notSent = `Not sent at first ${tag}`;
    await typeInEditor(notSent);
    await key('Enter');
    const failedShown = await until(`${q('[data-ui="message-pending"][data-state="failed"] [data-ui="message-retry"]')}`, 10000);
    await stop();
    await clickOn('[data-ui="message-retry"]');
    const retried = await until(`${messageWith(notSent)} && !${q('[data-ui="message-pending"]')}`, 8000);
    const tries = sent.slice(mark).filter((r) => r.method === 'POST' && r.url.endsWith(`/conversations/${cid}/messages`));
    const triedKeys = new Set(tries.map((r) => r.headers['idempotency-key'] ?? r.headers['Idempotency-Key']));
    check(s, 'lost after its retries it says "Not sent" with Try again, which sends it with the same key, once', failedShown && retried && failed >= 3 && triedKeys.size === 1, { failed, tries: tries.length, keys: triedKeys.size });

    // A refusal: said under its bubble, with Discard.
    await typeInEditor('x'.repeat(4100));
    await key('Enter');
    const refusedShown = await until(`${q('[data-ui="message-pending"][data-state="refused"]')}`, 8000);
    const refusedWords = await js(`${q('[data-ui="message-pending"][data-state="refused"] .msg-failed')}?.textContent ?? null`);
    await clickOn('[data-ui="message-discard"]');
    const discarded = await until(`!${q('[data-ui="message-pending"]')}`, 4000);
    check(s, 'a refusal is said under its bubble in the catalog’s words, and Discard takes it away', refusedShown && refusedWords === words['problem.too_long'] && discarded, refusedWords);

    // ---------- Reply, react and take back, edit with Arrow Up, delete after its question ----------
    const focusMessage = (id) => js(`document.getElementById('message-${id}').focus()`);
    await focusMessage(replied.id);
    await clickOn(`#message-${replied.id} [data-ui="message-reply-button"]`);
    const replying = await until(`${q(`${thread} [data-ui="writer-replying"]`)}`, 4000);
    const answer = `Yes, see you there ${tag}`;
    await say(answer);
    const quoted = await js(`(() => { const m = ${messageWith(answer)}; const r = m?.querySelector('[data-ui="message-reply"]'); return r ? [r.getAttribute('href'), r.textContent] : null; })()`);
    check(s, 'Reply quotes the message above the field; the answer shows it, a link that opens history at it', replying && quoted?.[0] === `/messages/${cid}#message-${replied.id}` && quoted[1].includes(reply), quoted);

    await focusMessage(replied.id);
    const emoji = await js(`${q(`#message-${replied.id} [data-ui="message-quick"]`)}?.dataset.emoji`);
    await clickOn(`#message-${replied.id} [data-ui="message-quick"]`);
    const reacted = await until(`${q(`#message-${replied.id} [data-ui="message-reaction"][aria-pressed="true"]`)}`, 4000);
    await sleep(500);
    const theirView = (await api('GET', `/messages/${replied.id}`, undefined, other.token)).reactions;
    await clickOn(`#message-${replied.id} [data-ui="message-reaction"][aria-pressed="true"]`);
    const takenBack = await until(`!${q(`#message-${replied.id} [data-ui="message-reaction"]`)}`, 4000);
    await sleep(500);
    const afterBack = (await api('GET', `/messages/${replied.id}`, undefined, other.token)).reactions;
    check(s, 'a quick reaction is a toggle: given, the other side sees it; pressed again, taken back', reacted && takenBack && theirView.some((r) => r.emoji === emoji && r.count === 1) && afterBack.length === 0, { emoji, theirView, afterBack });

    // The other side reacts: it arrives by the stream.
    const answerId = await js(`${messageWith(answer)}.dataset.id`);
    await api('PUT', `/messages/${answerId}/reactions/${encodeURIComponent(emoji)}`, {}, other.token);
    const theirReaction = await until(`${messageWith(answer)}?.querySelector('[data-ui="message-reaction"][aria-pressed="false"]')?.textContent.includes('1')`, 8000);
    check(s, "the other side's reaction arrives by the stream", theirReaction, emoji);

    await js(`${q(`${thread} [data-ui="editor-text"]`)}.focus()`);
    await key('ArrowUp');
    const editingShown = await until(`${q(`${thread} [data-ui="writer-editing"]`)} && ${q(`${thread} [data-ui="editor-text"]`)}.textContent.includes(${JSON.stringify(answer)})`, 4000);
    await js(`document.execCommand('selectAll')`);
    const edited = `Edited: yes ${tag}`;
    await typeText(edited);
    await key('Enter');
    const editedShown = await until(`${messageWith(edited)}?.querySelector('[data-ui="message-edited"]') && !${q(`${thread} [data-ui="writer-editing"]`)}`, 8000);
    check(s, 'Arrow Up in an empty field edits the last message; Enter saves it, which then says "edited"', editingShown && editedShown, await bodies());

    const editedId = await js(`${messageWith(edited)}.dataset.id`);
    await focusMessage(editedId);
    await clickOn(`#message-${editedId} [data-ui="menu-trigger"]`);
    if (!(await until(`${q('[data-ui="menu-item"][data-value="delete"]')}`, 4000))) {
        const seen = await js(`(() => { const t = document.querySelector('#message-${editedId} [data-ui="menu-trigger"]'); const r = t?.getBoundingClientRect(); const at = r && document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2); return { trigger: !!t, expanded: t?.getAttribute('aria-expanded'), rect: r && [r.x, r.y, r.width, r.height], at: at && (at.dataset.ui || at.className || at.tagName), menu: !!document.querySelector('[role=menu]'), items: [...document.querySelectorAll('[data-ui="menu-item"]')].map((i) => i.dataset.value), active: document.activeElement?.className }; })()`);
        throw new Error('no Delete in the message menu: ' + JSON.stringify(seen));
    }
    await clickOn('[data-ui="menu-item"][data-value="delete"]');
    const asks = await until(`${ui('prompt')}`, 4000);
    await until(ui('remove-confirm'), 4000);
    const askFocus = await focused();
    if (!(await js(`!!${ui('remove-confirm')}`))) throw new Error('no confirm in the prompt: ' + (await js(`[...document.querySelectorAll('[data-ui="prompt"]')].map((p) => p.outerHTML.slice(0, 600)).join(' | ')`)));
    await clickOn('[data-ui="remove-confirm"]');
    const removed = await until(`${q(`#message-${editedId} [data-ui="message-deleted"]`)}`, 8000);
    check(s, 'Delete asks first (focus on Cancel), then leaves "Message deleted" in its place', asks && askFocus.includes(words['web.cancel']) && removed, askFocus);
    // The question gives focus back once it has faded out, which can be after the message went: not while the checks below move it.
    await until(`!document.querySelector('[data-ui="prompt"], .ui-backdrop')`, 5000);

    // ---------- A picture ----------
    const dir = mkdtempSync(join(tmpdir(), 'una-e2e-messages-'));
    const picture = join(dir, 'chat picture.png');
    writeFileSync(picture, PNG);
    const { result: doc } = await send('DOM.getDocument', { depth: 0 });
    const { result: node } = await send('DOM.querySelector', { nodeId: doc.root.nodeId, selector: `${thread} [data-ui="writer-attach"]` });
    await send('DOM.setFileInputFiles', { nodeId: node.nodeId, files: [picture] });
    const uploaded = await until(`${q('[data-ui="writer-file"][data-state="done"]')}`, 10000);
    const pictures = await count(`${thread} .msg-image img`);
    await js(`${q(`${thread} [data-ui="editor-text"]`)}.focus()`);
    await key('Enter');
    const pictureShown = await until(`document.querySelectorAll('${thread} .msg-image img').length === ${pictures + 1}`, 10000);
    check(s, 'a picture attached is uploaded, sent with Enter and shown in the conversation', uploaded && pictureShown, { pictures });

    // ---------- Typing and Seen ----------
    await theirs(`/conversations/${cid}/typing`, undefined);
    const typing = await until(`${q('[data-ui="thread-sub"]')}?.textContent === ${JSON.stringify(plural('web.messages.typing', 1, { name: otherName }))}`, 6000);
    check(s, 'the other side typing shows under the name', typing, await textOf('[data-ui="thread-sub"]'));
    const mine = (await api('GET', `/conversations/${cid}/messages?limit=1`, undefined, me.token)).items[0];
    await theirs(`/conversations/${cid}/read`, { message_id: mine.id });
    const seen = await until(`${q(`#message-${mine.id} [data-ui="message-seen"]`)}`, 8000);
    check(s, '"Seen" under my newest message once the other side has read it', seen && (await count(`${thread} [data-ui="message-seen"]`)) === 1, mine.id);

    // ---------- Keyboard alone through a message's actions ----------
    await focusMessage(replied.id);
    await key('Tab');
    const firstTool = await js(`document.activeElement?.dataset.ui`);
    for (let i = 0; i < 4; i++) await key('Tab');
    const trigger = await js(`document.activeElement?.dataset.ui === 'menu-trigger' && document.activeElement.closest('[data-ui="message"]')?.dataset.id`);
    await key('Enter');
    const menuOpen = await until(`${q('[role=menu]')}`, 4000);
    await key('Escape');
    await sleep(200);
    const back = await js(`document.activeElement?.dataset.ui === 'menu-trigger'`);
    check(s, "a message's actions by keyboard: Tab from it reaches its quick reactions, Reply and More; More opens its menu, Escape comes back", firstTool === 'message-quick' && trigger === replied.id && menuOpen && back, { firstTool, trigger });
    await shot('messages-1280-light');

    // ---------- A group's chat whose posts are its admins' ----------
    const news = await api('POST', '/groups', { display_name: `Admins speak ${tag}`, post_policy: 'admins' }, writer.token);
    await api('POST', `/groups/${news.id}/membership`, {}, me.token);
    await go(`/groups/${news.id}`);
    await until(ui('group-chat'), 8000);
    await clickOn('[data-ui="group-chat"]');
    const talkOpen = await until(`/^\\/messages\\/\\d+$/.test(location.pathname) && ${q('[data-ui="writer-refused"]')}`, 10000);
    const note = await textOf('[data-ui="writer-refused"]');
    const chip = await textOf(`${thread} [data-ui="conversation-context"]`);
    check(s, "a group's Group chat opens its talk; where the group's admins post, the composer says so instead", talkOpen && note === words['web.messages.refused.admins_only'] && chip === words['web.messages.group_chat'], { note, chip });
    const talkId = await js(`location.pathname.split('/')[2]`);

    // ---------- An event's chat ----------
    const meetup = await api('POST', '/events', { title: `Meetup ${tag}`, starts_at: '2027-02-01T18:00:00Z', timezone: 'UTC' }, me.token);
    await go(`/events/${meetup.id}`);
    await until(ui('event-chat'), 8000);
    await clickOn('[data-ui="event-chat"]');
    const eventTalk = await until(`/^\\/messages\\/\\d+$/.test(location.pathname) && ${q(`${thread} [data-ui="writer"]`)}`, 10000);
    const eventChip = await textOf(`${thread} [data-ui="conversation-context"]`);
    check(s, "an event's organizer opens its chat from its page", eventTalk && eventChip === words['web.messages.event_chat'], eventChip);

    const theirMeetup = await api('POST', '/events', { title: `Not mine ${tag}`, starts_at: '2027-02-01T18:00:00Z', timezone: 'UTC' }, writer.token);
    const mayEdit = (await api('GET', `/events/${theirMeetup.id}`, undefined, me.token)).viewer.can_edit;
    await go(`/events/${theirMeetup.id}`);
    // The whole event, which is what would draw the chat, and not what a list held of it.
    const drawn = await until(`${q('article [data-ui="event-facts"]')} && !${q('article[aria-busy="true"]')} && document.body.textContent.includes('Not mine ${tag}')`, 8000);
    check(s, "staff who may edit another's event aren't offered its chat, which isn't theirs", mayEdit === true && !!drawn && (await count('[data-ui="event-chat"]')) === 0, { mayEdit, drawn });

    // ---------- Someone else's conversation, and a guest ----------
    const elsewhere = await api('POST', '/conversations', { member_ids: [ids.other], text: 'Just us' }, writer.token);
    await go(`/messages/${elsewhere.id}`);
    const notFound = await until(ui('not-found'), 8000);
    check(s, "another's conversation by its address is not found", notFound, elsewhere.id);

    const jar = (await send('Network.getAllCookies')).result.cookies.map((c) => ({ name: c.name, value: c.value, domain: c.domain, path: c.path, secure: c.secure, httpOnly: c.httpOnly, ...(c.sameSite ? { sameSite: c.sameSite } : {}), ...(c.session ? {} : { expires: c.expires }) }));
    await send('Network.clearBrowserCookies');
    await go(`/messages/${cid}`);
    const guestAt = await js(`location.pathname + location.search`);
    check(s, 'a guest on a conversation’s address is sent to sign in, and back to it after', guestAt === `/sign-in?next=${encodeURIComponent(`/messages/${cid}`)}`, guestAt);
    await send('Network.setCookies', { cookies: jar });

    // ---------- 390 px: one pane, the bar giving way in a conversation; right to left ----------
    const bar = (await api('GET', '/admin/layout/menus', undefined, admin.token)).find((m) => m.name === 'application');
    const strip = (items) => items.map(({ label, label_key, icon, target, visible_to }) => ({ label, label_key, icon, target, ...(visible_to ? { visible_to } : {}) }));
    await confirmed(admin);
    await api('PUT', '/admin/layout/menus/application', { items: [{ label: 'Home', label_key: 'menu.home', icon: 'house', target: { type: 'route', path: '/' } }, { label: 'Messages', label_key: 'menu.messages', icon: 'message-circle', target: { type: 'route', path: '/messages' }, visible_to: ['member'] }, ...strip(bar.items.slice(1, 3))] }, admin.token);
    await theirs(`/conversations/${cid}/messages`, { text: `For the phone ${tag}` });
    await viewport(390, 844);
    await go('/messages');
    await until(`document.querySelector('[data-ui="conversation-row"]')`, 8000);
    // The bar's count comes by the stream, a moment after the rows: wait for it before reading.
    await until(`[...(document.querySelector('[data-ui="tabbar"]')?.querySelectorAll('a') ?? [])].find((a) => a.getAttribute('href') === '/messages')?.querySelector('[data-ui="nav-count"]')?.textContent === '1'`, 8000);
    const phoneInbox = await js(`(() => { const bar = document.querySelector('[data-ui="tabbar"]'); const item = bar && [...bar.querySelectorAll('a')].find((a) => a.getAttribute('href') === '/messages'); return { bar: bar && getComputedStyle(bar).display !== 'none', count: item?.querySelector('[data-ui="nav-count"]')?.textContent ?? null, pane: getComputedStyle(document.querySelector('.messenger-pane')).display, wide: document.documentElement.scrollWidth <= document.documentElement.clientWidth }; })()`);
    await shot('messages-390-inbox');
    await clickOn(`[data-ui="conversation-row"][data-id="${cid}"] a`);
    await until(`${q(`${thread}[data-id="${cid}"][data-phase="ready"]`)}`, 8000);
    await sleep(300);
    const phoneThread = await js(`(() => { const bar = document.querySelector('[data-ui="tabbar"]'); return { bar: bar ? getComputedStyle(bar).display : null, inbox: getComputedStyle(document.querySelector('.messenger-inbox')).display, writer: document.querySelector('${thread} [data-ui="writer"]').getBoundingClientRect().bottom <= innerHeight + 1, wide: document.documentElement.scrollWidth <= document.documentElement.clientWidth, back: !!document.querySelector('[data-ui="thread-back"]')?.offsetParent }; })()`);
    await shot('messages-390-thread');
    check(s, "at 390 px: the inbox is the page with the phone bar's Messages and its count; a conversation is another, the bar gives way to the composer, Back returns; nothing sideways", phoneInbox.bar && phoneInbox.count === '1' && phoneInbox.pane === 'none' && phoneInbox.wide && phoneThread.bar === 'none' && phoneThread.inbox === 'none' && phoneThread.writer && phoneThread.wide && phoneThread.back, { phoneInbox, phoneThread });
    await api('PUT', '/admin/layout/menus/application', { items: strip(bar.items) }, admin.token);
    await viewport(1280, 800);

    await go(`/messages/${cid}`);
    await until(`${q(`${thread}[data-phase="ready"]`)}`, 8000);
    await js(`document.documentElement.dir = 'rtl'`);
    await sleep(150);
    const sides = await js(`(() => { const mine = [...document.querySelectorAll('${thread} [data-ui="message"][data-mine] .msg-bubble')].pop().getBoundingClientRect(); const theirs = [...document.querySelectorAll('${thread} [data-ui="message"]:not([data-mine]) .msg-bubble')].pop().getBoundingClientRect(); return [Math.round(mine.left), Math.round(theirs.left)]; })()`);
    check(s, 'right to left: my bubbles at the inline end, the left; theirs at the start', sides[0] < sides[1], sides);
    await shot('messages-1280-rtl');
    await js(`document.documentElement.dir = 'ltr'`);

    // ---------- Older history, with nothing moving ----------
    let last = null;
    for (let i = 0; i < 40; i++) last = await theirs(`/conversations/${crew.id}/messages`, { text: `Backlog ${i} ${tag}` });
    await api('POST', `/conversations/${crew.id}/read`, { message_id: last.id }, me.token);
    await go(`/messages/${crew.id}`);
    await until(`${q(`${thread}[data-phase="ready"]`)} && ${q('[data-ui="thread-older"]')}`, 10000);
    await sleep(600);
    const shownBefore = await count(`${thread} [data-ui="message"]`);
    const anchor = await js(`document.querySelector('${thread} [data-ui="message"]').dataset.id`);
    // Its bubble's foot: the message stops being the first of its run when the older ones come, and loses its name.
    const topBefore = await js(`(() => { const s = ${q('[data-ui="thread-scroll"]')}; s.scrollTop = 0; return Math.round(document.querySelector('#message-${anchor} .msg-bubble').getBoundingClientRect().bottom); })()`);
    const more = await until(`document.querySelectorAll('${thread} [data-ui="message"]').length > ${shownBefore}`, 8000);
    await sleep(300);
    const topAfter = await js(`Math.round(document.querySelector('#message-${anchor} .msg-bubble').getBoundingClientRect().bottom)`);
    check(s, 'scrolled to the top, older messages come above with the scroll kept: what was read stays where it was', more && Math.abs(topAfter - topBefore) <= 3, { shownBefore, topBefore, topAfter });

    // The owner's account suspended while this is open: what older messages offer follows, not the newest alone.
    {
        const early = await js(`document.querySelector('${thread} [data-ui="message"]:not([data-mine])').dataset.id`);
        const deletes = async () => {
            await focusMessage(early);
            await clickOn(`#message-${early} [data-ui="menu-trigger"]`);
            await until(q('[data-ui="menu-item"]'), 4000);
            const offered = await js(`!!${q('[data-ui="menu-item"][data-value="delete"]')}`);
            await key('Escape');
            await until(`!${q('[role=menu]')}`, 4000);
            return offered;
        };
        /** Read again until it is as `want` says, or the time is up. */
        const settles = async (want) => {
            for (let i = 0; i < 12; i++) {
                if ((await deletes()) === want) return true;
                await sleep(400);
            }
            return false;
        };
        const before = await deletes();
        stand(me, 'suspended');
        let without = false;
        try {
            without = await settles(false);
        } finally {
            stand(me, 'active');
        }
        const again = await settles(true);
        check(s, "an older message's Delete goes with the owner's standing and comes back with it, with no reload", before && without && again, { before, without, again });

        // Suspended while the messages are on their way: they were answered as it stood before.
        const paused = [];
        const letGo = await intercept([{ urlPattern: `*/api/v1/conversations/${crew.id}/messages*`, requestStage: 'Response' }], (p) => paused.push(p));
        let late = null;
        let held = 0;
        try {
            await go('/messages');
            await go(`/messages/${crew.id}#message-${early}`);
            for (let i = 0; i < 50 && paused.length < 2; i++) await sleep(100);
            held = paused.length;
            stand(me, 'suspended');
            await until(ui('standing'), 10000);
            for (const p of paused) go_on(p);
            await letGo();
            await until(`${q(`${thread}[data-phase="ready"]`)} && document.getElementById('message-${early}')`, 10000);
            late = await settles(false);
        } finally {
            stand(me, 'active');
        }
        const back = await settles(true);
        check(s, 'messages answered before a suspension and shown after it lose their Delete too', held >= 2 && late === true && back, { held, late, back });
    }

    // ==================== Stage 4i: finding and keeping ====================
    const s4 = 'messages 4i';
    const ready = (c) => until(`${q(`${thread}[data-id="${c}"][data-phase="ready"]`)}`, 10000);
    const openMenu = async (id) => {
        await focusMessage(id);
        await clickOn(`#message-${id} [data-ui="menu-trigger"]`);
        return until(`${q('[role=menu]')}`, 4000);
    };
    const menuItems = () => js(`[...document.querySelectorAll('[data-ui="menu-item"]')].map((i) => i.dataset.value)`);

    // ---------- A refused message given back ----------
    await go(`/messages/${cid}`);
    await ready(cid);
    await typeInEditor('y'.repeat(4100));
    await key('Enter');
    const refusedAgain = await until(`${q('[data-ui="message-pending"][data-state="refused"] [data-ui="message-edit-refused"]')}`, 8000);
    await clickOn('[data-ui="message-edit-refused"]');
    const givenBack = await until(`!${q('[data-ui="message-pending"]')} && ${q(`${thread} [data-ui="editor-text"]`)}.textContent.length === 4100`, 4000);
    check(s4, 'a refused message has Edit, which gives its words back to the field to change and send', refusedAgain && givenBack, await js(`${q(`${thread} [data-ui="editor-text"]`)}.textContent.length`));
    await js(`${q(`${thread} [data-ui="editor-text"]`)}.focus()`);
    await js(`document.execCommand('selectAll')`);
    await key('Backspace');

    // ---------- The media viewer ----------
    await clickOn(`${thread} [data-ui="message-image"]`);
    const viewerOpen = await until(`${q('[data-ui="media-viewer"]')}?.open`, 6000);
    await key('Escape');
    const viewerClosed = await until(`!${q('[data-ui="media-viewer"]')}`, 4000);
    check(s4, 'a picture opens in the media viewer, not a tab; Escape closes it', viewerOpen && viewerClosed, { viewerOpen, viewerClosed });

    // ---------- Report ----------
    await openMenu(mine.id);
    const ownItems = await menuItems();
    await key('Escape');
    await sleep(200);
    await openMenu(replied.id);
    const theirItems = await menuItems();
    await clickOn('[data-ui="menu-item"][data-value="report"]');
    const reportForm = await until(ui('report-form'), 6000);
    mark = sent.length;
    await clickOn('[data-ui="report-submit"]');
    const reportClosed = await until(`!${ui('report-form')}`, 6000);
    const reportPosts = sent.slice(mark).filter((r) => r.method === 'POST' && r.url.endsWith('/api/v1/reports')).length;
    let reportedAgain = null;
    await api('POST', '/reports', { subject_type: 'message', subject_id: replied.id, reason: 'spam' }, me.token).catch((e) => (reportedAgain = e.message));
    check(s4, "Report is in the menu of another's message, not of mine; its dialog sends the report of the message", !ownItems.includes('report') && theirItems.includes('report') && reportForm && reportClosed && reportPosts === 1 && /409 already_reported/.test(reportedAgain ?? ''), { ownItems, theirItems, reportPosts, reportedAgain });

    // ---------- Saved ----------
    await openMenu(replied.id);
    await clickOn('[data-ui="menu-item"][data-value="save"]');
    await sleep(600);
    await go(`/messages/${cid}/details?tab=saved`);
    const savedHere = await until(`${q(`[data-ui="details-saved"] [data-ui="found-row"][data-id="${replied.id}"]`)}`, 8000);
    const tabCurrent = await js(`${q('[data-ui="details-tabs"] [data-tab="saved"]')}?.getAttribute('aria-current')`);
    check(s4, "saved from its menu, the message is in the conversation's details under Saved", savedHere && tabCurrent === 'page', tabCurrent);
    await api('PUT', `/messages/${last.id}/save`, undefined, me.token);
    await go('/messages/saved');
    const groupWhere = await until(`${q(`[data-ui="found-row"][data-id="${last.id}"] [data-ui="found-where"]`)}?.textContent === ${JSON.stringify(fill('web.messages.found_in', { name: `Crew ${tag}` }))}`, 8000);
    check(s4, 'a saved message of a group says which conversation it is in', groupWhere, await textOf(`[data-ui="found-row"][data-id="${last.id}"]`));
    const savedRow = await until(`${q(`[data-ui="found-row"][data-id="${replied.id}"]`)}`, 8000);
    // Its conversation is named by its author, the other member: said once, with no "in …".
    const savedWhere = await js(`${q(`[data-ui="found-row"][data-id="${replied.id}"]`)}?.textContent.includes(${JSON.stringify(otherName)}) && !${q(`[data-ui="found-row"][data-id="${replied.id}"] [data-ui="found-where"]`)}`);
    await shot('messages-saved-1280');
    const savedHref = await js(`${q(`[data-ui="found-row"][data-id="${replied.id}"] a`)}.getAttribute('href')`);
    check(s4, 'Saved messages lists it by its author (a direct conversation’s name), a link opening history at it', savedRow && savedWhere && savedHref === `/messages/${cid}#message-${replied.id}`, savedHref);
    await api('DELETE', `/messages/${replied.id}/save`, undefined, me.token);
    const goneLive = await until(`!${q(`[data-ui="found-row"][data-id="${replied.id}"]`)}`, 8000);
    await api('PUT', `/messages/${replied.id}/save`, undefined, me.token);
    const backLive = await until(`${q(`[data-ui="found-row"][data-id="${replied.id}"]`)} && ${q(`[data-ui="found-row"][data-id="${replied.id}"]`)} === document.querySelector('[data-ui="found-row"]')`, 8000);
    check(s4, "another device's unsave takes it out of the list and its save brings it back on top, by the stream", goneLive && backLive, { goneLive, backLive });
    await clickOn(`[data-ui="found-row"][data-id="${replied.id}"] [data-ui="found-unsave"]`);
    const unsavedRow = await until(`!${q(`[data-ui="found-row"][data-id="${replied.id}"]`)}`, 6000);
    await sleep(300);
    const stillSaved = (await api('GET', `/messages/${replied.id}`, undefined, me.token)).viewer.saved;
    check(s4, 'Unsave in the list takes it out of the saved messages', unsavedRow && stillSaved === false, stillSaved);

    // ---------- Mentions ----------
    const myHandle = (await api('GET', `/profiles/${ids.me}`, undefined, me.token)).handle;
    await theirs(`/conversations/${crew.id}/messages`, { text: `@${myHandle} look at this ${tag}` });
    await go('/messages?filter=mentions');
    const mentionsRow = await until(`${q(`[data-ui="conversation-row"][data-id="${crew.id}"]`)}`, 8000);
    const mentionRows = await js(`[...document.querySelectorAll('[data-ui="conversation-row"]')].map((r) => [r.dataset.id, !!r.querySelector('.inbox-mention')])`);
    const chipCurrent = await js(`${q('[data-ui="inbox-filters"] [data-filter="mentions"]')}?.getAttribute('aria-current')`);
    check(s4, 'the Mentions chip lists the conversations where I am mentioned and haven’t read it, each with its @', mentionsRow && chipCurrent === 'page' && mentionRows.every(([, at]) => at) && !mentionRows.some(([id]) => id === cid), mentionRows);

    // ---------- Search in a conversation ----------
    await go(`/messages/${crew.id}`);
    await ready(crew.id);
    await clickOn(`${thread} [data-ui="thread-search"]`);
    await until(ui('details-search-field'), 6000);
    await js(`${ui('details-search-field')}.focus()`);
    await typeText('Backlog 7');
    await key('Enter');
    const hits = await until(`document.querySelectorAll('[data-ui="details-search"] [data-ui="found-row"]').length === 1`, 8000);
    const searchAt = await js(`location.pathname + location.search`);
    await shot('messages-search-1280');
    const hit = await js(`${q('[data-ui="details-search"] [data-ui="found-row"]')}?.dataset.id`);
    await clickOn('[data-ui="details-search"] [data-ui="found-row"] a');
    const openedAt = await until(`location.hash === '#message-${hit}' && ${q(`#message-${hit}[data-named]`)} && document.activeElement?.id === 'message-${hit}'`, 8000);
    check(s4, 'Search in a conversation lists its hits under the words in the address; a hit opens history at it', hits && searchAt === `/messages/${crew.id}/details?tab=search&q=Backlog%207` && openedAt, { searchAt, hit, at: await js('location.pathname + location.hash') });
    await go(`/messages/${crew.id}/details?tab=search&q=zzqqxx`);
    const noHits = await until(`${q('[data-ui="details-search"] [data-ui="found-none"]')}`, 8000);
    check(s4, 'words found nowhere say so', noHits, null);

    // ---------- Details: mute, star, rename, add and remove ----------
    await go(`/messages/${crew.id}/details`);
    const membersShown = await until(`document.querySelectorAll('[data-ui="details-member"]').length === 3`, 8000);
    const ownerChip = await js(`${q(`[data-ui="details-member"][data-id="${ids.me}"] [data-ui="details-role"]`)}?.textContent.trim()`);
    await shot('messages-details-1280');
    check(s4, "a group's details list its members with the owner's role", membersShown && ownerChip === words['web.messages.role.owner'], ownerChip);
    await clickOn('[data-ui="details-mute"]');
    await clickOn('[data-ui="details-star"]');
    const flagged = await until(`(() => { const r = ${q(`[data-ui="conversation-row"][data-id="${crew.id}"]`)}; return r && r.hasAttribute('data-muted') && r.querySelector('.inbox-star'); })()`, 6000);
    await sleep(400);
    const crewNow = await api('GET', `/conversations/${crew.id}`, undefined, me.token);
    check(s4, 'Mute and Star are switches, kept, and the inbox row shows them', flagged && crewNow.viewer.muted && crewNow.viewer.starred, crewNow.viewer);
    await js(`${ui('details-name-field')}.focus(); ${ui('details-name-field')}.select()`);
    const newName = `Renamed crew ${tag}`;
    await typeText(newName);
    await key('Enter');
    const renamed = await until(`${q('[data-ui="thread-name"]')}?.textContent === ${JSON.stringify(newName)} && ${q(`[data-ui="conversation-row"][data-id="${crew.id}"] [data-ui="conversation-name"]`)}?.textContent.trim() === ${JSON.stringify(newName)}`, 8000);
    const theirTitle = (await api('GET', `/conversations/${crew.id}`, undefined, other.token)).title;
    check(s4, "the owner renames the group in place: its header, its row and the others' conversation have the name", renamed && theirTitle === newName, theirTitle);
    const known = new Set(Object.values(ids));
    const extra = (await api('GET', '/people?limit=50', undefined, me.token)).items.find((p) => !known.has(p.id) && p.kind !== 'group' && p.display_name.length >= 3);
    await clickOn('[data-ui="details-add"]');
    await until(ui('details-adding'), 4000);
    await js(`${q('[data-ui="details-adding"] [data-ui="new-to"]')}.focus()`);
    await typeText(extra.display_name.slice(0, 4));
    const offered = await until(`${q(`[data-ui="details-adding"] [data-ui="new-found"] [data-id="${extra.id}"]`)}`, 8000);
    await clickOn(`[data-ui="details-adding"] [data-ui="new-found"] [data-id="${extra.id}"]`);
    await clickOn('[data-ui="details-add-confirm"]');
    const added = await until(`${q(`[data-ui="details-member"][data-id="${extra.id}"]`)} && ${q('[data-ui="details-count"]')}?.textContent === ${JSON.stringify(plural('web.messages.members', 4))}`, 8000);
    const addError = await textOf('[data-ui="details-add-error"]');
    check(s4, 'the owner adds someone with the picker: they are a member, the count says four', offered && added, { extra: extra.id, addError });
    await clickOn(`[data-ui="details-member"][data-id="${extra.id}"] [data-ui="details-remove"]`);
    await until(ui('question-confirm'), 4000);
    const removeFocus = await focused();
    await clickOn('[data-ui="question-confirm"]');
    const removedMember = await until(`!${q(`[data-ui="details-member"][data-id="${extra.id}"]`)} && ${q('[data-ui="details-count"]')}?.textContent === ${JSON.stringify(plural('web.messages.members', 3))}`, 8000);
    const crewMembers = (await api('GET', `/conversations/${crew.id}/members`, undefined, me.token)).items.map((m) => m.profile.id);
    check(s4, 'and removes them after a question (focus on Cancel): out of the list and of the group', removedMember && removeFocus.includes(words['web.cancel']) && !crewMembers.includes(extra.id), { removeFocus, crewMembers });

    // ---------- Clear history for me ----------
    await go(`/messages/${cid}/details`);
    await ready(cid);
    const hadMessages = await count(`${thread} [data-ui="message"]`);
    await until(ui('details-clear'), 8000);
    await clickOn('[data-ui="details-clear"]');
    await until(ui('question-confirm'), 4000);
    await clickOn('[data-ui="question-confirm"]');
    const clearedView = await until(`document.querySelectorAll('${thread} [data-ui="message"]').length === 0`, 8000);
    const mineAfter = (await api('GET', `/conversations/${cid}/messages?limit=5`, undefined, me.token)).items.length;
    const theirsAfter = (await api('GET', `/conversations/${cid}/messages?limit=5`, undefined, other.token)).items.length;
    check(s4, 'Clear history for me, after a question: my history is empty, the other side keeps theirs', hadMessages > 0 && clearedView && mineAfter === 0 && theirsAfter > 0, { hadMessages, mineAfter, theirsAfter });

    // ---------- Leave a group, leave a talk ----------
    const leaving = await api('POST', '/conversations', { member_ids: [ids.other, ids.writer], title: `Leaving ${tag}`, text: 'Bye soon' }, me.token);
    await go(`/messages/${leaving.id}/details`);
    await until(`${ui('details-leave')} && !document.documentElement.dataset.vt`, 8000);
    const leaveWords = await textOf('[data-ui="details-leave"]');
    await clickOn('[data-ui="details-leave"]');
    await until(ui('question-confirm'), 4000);
    await clickOn('[data-ui="question-confirm"]');
    const left = await until(`location.pathname === '/messages' && !${q(`[data-ui="conversation-row"][data-id="${leaving.id}"]`)}`, 8000);
    const leftIt = await api('GET', `/conversations/${leaving.id}`, undefined, me.token).then(
        () => 'still there',
        (e) => e.message,
    );
    const newOwner = (await api('GET', `/conversations/${leaving.id}/members`, undefined, other.token)).items.find((m) => m.role === 'owner')?.profile.id;
    check(s4, 'Leave a group after a question: back to the inbox without it; the member who joined first owns it now', leaveWords === words['web.messages.leave'] && left && /404/.test(leftIt) && [ids.other, ids.writer].includes(newOwner), { leftIt, newOwner });
    await go(`/messages/${talkId}/details`);
    await until(`${ui('details-leave')} && !document.documentElement.dataset.vt`, 8000);
    const talkWords = await textOf('[data-ui="details-leave"]');
    const talkLink = await js(`${q('[data-ui="details-context"] a')}?.getAttribute('href')`);
    await clickOn('[data-ui="details-leave"]');
    await until(ui('question-confirm'), 4000);
    await clickOn('[data-ui="question-confirm"]');
    const leftTalk = await until(`location.pathname === '/messages' && !${q(`[data-ui="conversation-row"][data-id="${talkId}"]`)}`, 8000);
    const inboxNow = (await api('GET', '/conversations?limit=100', undefined, me.token)).items.map((c) => c.id);
    check(s4, "a talk's details link to its group, and Leave chat leaves it", talkWords === words['web.messages.leave_chat'] && talkLink === `/groups/${news.id}` && leftTalk && !inboxNow.includes(talkId), { talkWords, talkLink });

    // ---------- The messenger's chunk on intent ----------
    await go('/');
    await until(`document.querySelector('[data-ui="rail"] a[href="/messages"]')`, 8000);
    await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: 600, y: 790 });
    await sleep(300);
    const messengerChunk = `performance.getEntriesByType('resource').some((r) => /\\/messenger-[^/]*\\.js$/.test(r.name))`;
    const coldBefore = !(await js(messengerChunk));
    const railAt = await js(`(() => { const r = document.querySelector('[data-ui="rail"] a[href="/messages"]').getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
    await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: railAt[0], y: railAt[1] });
    const warmed = await until(messengerChunk, 5000);
    check(s4, "the messenger's chunk loads when the pointer reaches the rail's Messages, not before", coldBefore && warmed, { coldBefore, warmed });

    // ---------- A long press on touch ----------
    await viewport(390, 844);
    await send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
    await go(`/messages/${crew.id}`);
    await ready(crew.id);
    await sleep(400);
    const bubble = await js(`(() => { const b = [...document.querySelectorAll('${thread} [data-ui="message"]:not([data-mine]) .msg-meta time')].pop(); b.scrollIntoView({ block: 'center' }); const r = b.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
    await send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: bubble[0], y: bubble[1] }] });
    await sleep(750);
    await send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    const pressMenu = await until(`${q('[role=menu]')} && ${q('[data-ui="menu-item"][data-value="reply"]')}`, 4000);
    await key('Escape');
    await send('Emulation.setTouchEmulationEnabled', { enabled: false });
    await viewport(1280, 800);
    check(s4, 'on touch a long press on a message opens its menu', pressMenu, bubble);
}
