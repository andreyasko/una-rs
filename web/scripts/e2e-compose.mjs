// Stage 4c's browser checks, run by scripts/e2e.mjs with its tools (`t`): a
// member writes a post with an attachment and sees it; a refused post says
// why at its field; a post is edited and deleted; comments are written,
// answered, edited and deleted; another account's comment arrives live;
// reactions follow the server's counts and are taken back when refused; a
// write whose answer was dropped isn't made twice; a report is sent.
//
// The parts sit in the member app's page (src/member/): the composer above
// a feed, the bar on its cards and on the item view, the thread under the
// item. What is written reaches the open lists through the store, so the
// checks of a post appearing, changing and leaving are the join's too.
//
// Words are compared with the catalog the server serves (`t.words`), which
// scripts/e2e.mjs holds to the tree's: nothing is stood in.

import { reactionChecks } from './e2e-reactions.mjs';
import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const PNG = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==', 'base64');

export async function composeChecks(t) {
    const { api, verifyEmail, go, js, until, key, typeText, clickOn, check, ui, send, alone, sleep, signInAs, clearSession, viewport, sent, words, focused, shot, admin, confirmed } = t;
    const s = 'compose';
    const said = (text, k) => text === words[k];
    /** A field's error by its code, as the app words it: a module's words, the app's own, else the line that names the code. */
    const fieldSaid = (text, code) => text === (words[`problem.${code}`] ?? words[`web.problem.${code}`] ?? words['web.problem.field'].replace('{code}', code));
    const q = (selector) => `document.querySelector(${JSON.stringify(selector)})`;
    const count = (selector) => js(`document.querySelectorAll(${JSON.stringify(selector)}).length`);
    const textOf = (selector) => js(`${q(selector)}?.textContent.trim() ?? null`);
    const menu = async (within, value) => {
        await clickOn(`${within} [data-ui="menu-trigger"]`);
        await until(`${q(`[data-ui="menu-item"][data-value="${value}"]`)}`, 4000);
        await clickOn(`[data-ui="menu-item"][data-value="${value}"]`);
    };
    /** Answers the next requests the pattern matches with `act(paused)`; returns how to stop. */
    const intercept = async (patterns, act) => {
        const restore = alone('Fetch.requestPaused', act);
        await send('Fetch.enable', { patterns });
        return async () => {
            await send('Fetch.disable');
            restore();
        };
    };
    const go_on = (p) => void send('Fetch.continueRequest', { requestId: p.requestId });
    const problem = (p, status, code, errors) =>
        void send('Fetch.fulfillRequest', {
            requestId: p.requestId,
            responseCode: status,
            responseHeaders: [{ name: 'content-type', value: 'application/problem+json' }],
            body: Buffer.from(JSON.stringify({ code, errors })).toString('base64'),
        });

    // The run's own accounts: una-rs takes ten sign-ups an hour from one address, and the run is at that
    // (scripts/e2e.mjs, "Accounts"). The writer has posted nothing yet; the run's other member reads and answers.
    const writer = t.writer;
    const reader = t.other;
    verifyEmail(reader.email);
    const me = await api('GET', '/me', undefined, writer.token);
    const profile = me.active_profile_id;
    const readerMe = await api('GET', '/me', undefined, reader.token);
    const readerHandle = readerMe.profiles[0].handle;
    const draftKey = `una.draft.${me.account.id}.${profile}.new`;
    const timeline = () => api('GET', `/profiles/${profile}/timeline`, undefined, writer.token);

    const dir = mkdtempSync(join(tmpdir(), 'una-e2e-compose-'));
    const picture = join(dir, 'e2e picture.png');
    writeFileSync(picture, PNG);
    const attach = async (file) => {
        const { result: doc } = await send('DOM.getDocument', { depth: 0 });
        const { result: node } = await send('DOM.querySelector', { nodeId: doc.root.nodeId, selector: '[data-ui="compose-file-input"]' });
        await send('DOM.setFileInputFiles', { nodeId: node.nodeId, files: [file] });
    };

    const feed = '[data-ui="feed"][data-feed="timeline.profile"]';
    const card = `${feed} [data-ui="feed-card"]`;

    await viewport(1280, 800);
    await clearSession();
    await signInAs(writer);

    // ---------- Where the composer is: the home feed, one's own timeline, a group one may post into ----------
    const homeSlot = await until(`${q('[data-ui="member-page"] .member-main [data-ui="composer-slot"] [data-ui="compose-open"]')}`, 8000);
    check(s, 'the composer is above the home feed', homeSlot, await js(`[...document.querySelectorAll('[data-ui="composer-slot"]')].map((e) => [e.dataset.feed, e.hidden])`));
    // ---------- What is being written, while what the account may do changes ----------
    // Each change of the site's switches has the page ask `/me` again (app/realtime.ts), and its answer differs here.
    await confirmed(admin);
    const switches = (await api('GET', '/admin/settings', undefined, admin.token)).find((g) => g.key === 'feature_switches').value;
    const reports = (on) => api('PUT', '/admin/settings/feature_switches', on ? switches : { ...switches, reports_enabled: false }, admin.token);
    const mayReport = async () => (await api('GET', '/me', undefined, writer.token)).permissions.join();
    const talk = (await api('POST', '/feed-posts', { body_html: '<p>Something to answer</p>' }, writer.token)).object.id;
    const written = {};
    let on = true;
    const missed = { held: false, changed: false, asked: false };
    try {
        // Changed after the page was made, with `/me` in it, and before its script runs: nothing told the page.
        const was = await mayReport();
        const scripts = [];
        const stop = await intercept([{ urlPattern: '*/assets/index-*.js' }], (p) => void scripts.push(p));
        const opening = go('/');
        for (let i = 0; i < 80 && !scripts.length; i++) await sleep(100);
        missed.held = scripts.length > 0;
        on = !on;
        await reports(on);
        missed.changed = was !== (await mayReport());
        // The server has told everyone who listens.
        await sleep(1000);
        for (const p of scripts) go_on(p);
        await opening;
        await stop();
        missed.asked = await until(`performance.getEntriesByType('resource').some((e) => e.name.endsWith('/api/v1/me'))`, 8000);
        for (const [path, field, open] of [
            ['/', '[data-ui="compose-form"] [data-ui="editor-text"]', '[data-ui="compose-open"]'],
            ['/posts/new', 'main form [data-ui="editor-text"]'],
            ['/groups/new', 'main form input:not([type="hidden"], [type="file"], [type="search"])'],
            ['/settings/profiles/new', '[data-ui="new-profile-form"] input[name="display_name"]'],
            [`/feed-posts/${talk}`, 'main [data-ui="comment-box"] textarea'],
        ]) {
            await go(path);
            if (open) {
                await until(q(open), 8000);
                await clickOn(open);
            }
            const shown = await until(q(field), 8000);
            // A change saved before the page's stream is open isn't heard by it.
            await until(`performance.getEntriesByName('una-realtime-live').length > 0`, 8000);
            await js(`(() => { const e = ${q(field)}; if (!e) return; e.focus(); e.__kept = true; performance.clearResourceTimings(); })()`);
            await typeText('Half a word');
            // A change is told to the pages whose stream is open: one that comes before a page's first `hello` isn't heard.
            await until(`performance.getEntriesByName('una-realtime-live').length > 0`, 15_000);
            const before = await mayReport();
            on = !on;
            await reports(on);
            const asked = await until(`performance.getEntriesByType('resource').some((e) => e.name.endsWith('/api/v1/me'))`, 8000);
            await sleep(500);
            const now = await js(`(() => { const e = ${q(field)}; return { kept: e?.__kept === true, text: (e?.value ?? e?.textContent ?? '').includes('Half a word'), focus: document.activeElement === e }; })()`);
            written[path.startsWith('/feed-posts') ? 'comment' : path] = { shown, asked, changed: before !== (await mayReport()), ...now };
            await js(`(() => { ${q(field)}?.select?.(); if (!${q(field)}?.select) document.execCommand('selectAll'); document.execCommand('delete'); })()`);
            await sleep(700);
        }
    } finally {
        if (!on) await reports(true);
        await api('DELETE', `/feed-posts/${talk}`, undefined, writer.token);
    }
    check(s, 'a page whose account may do something else since it was made asks what, once its stream is open', missed.held && missed.changed && missed.asked, missed);
    check(s, 'what is being written stays, with the focus in it, while what the account may do changes: a post, a new group, a new profile, a comment', Object.values(written).every((w) => Object.values(w).every(Boolean)), written);
    await go(`/people/${readerMe.active_profile_id}`);
    await until(q(feed), 8000);
    const elsewhere = await js(`({ slot: !!${ui('composer-slot')}, composer: !!${ui('compose-open')} })`);
    check(s, 'someone else’s page has none', !elsewhere.slot && !elsewhere.composer, elsewhere);
    const club = await api('POST', '/groups', { display_name: 'Writers of the check' }, writer.token);
    await go(`/groups/${club.id}`);
    const inGroup = await until(`${q('.member-main [data-ui="composer-slot"] [data-ui="compose-open"]')}`, 8000);
    await clickOn('[data-ui="compose-open"]');
    await until(ui('editor-text'));
    await typeText('A word to the group');
    await clickOn('[data-ui="compose-submit"]');
    const inFeed = await until(`${q(card)}?.textContent.includes('A word to the group')`, 12000);
    const groupPost = (await api('GET', `/profiles/${club.id}/timeline`, undefined, writer.token)).items[0];
    check(s, 'a group the member may post into has it above its timeline, and what is written there is posted into the group and shows on top', inGroup && inFeed && groupPost?.object.context_id === club.id && (await js(`${ui('composer-slot')}.dataset.context`)) === club.id, { inGroup, inFeed, context: groupPost?.object.context_id });
    await api('DELETE', `/feed-posts/${groupPost.object.id}`, undefined, writer.token);
    // More to create: the other kinds' forms, opened in this group.
    await clickOn('[data-ui="compose-open"]');
    await until(ui('editor-text'));
    await clickOn('[data-ui="compose-form"] [data-ui="compose-other"]');
    await until(q('[role="menu"] [role="menuitem"]'), 6000);
    const kinds = await js(`[...document.querySelectorAll('[role="menu"] [role="menuitem"]')].map((a) => a.getAttribute('href'))`);
    check(s, 'More to create lists the other kinds, each form opened in the group, and no new group', kinds.length > 0 && kinds.every((h) => h.endsWith(`context_id=${club.id}`)) && kinds.includes(`/posts/new?context_id=${club.id}`) && !kinds.some((h) => h.startsWith('/groups/') || h.startsWith('/feed')), kinds);
    await key('Escape');
    await clickOn('[data-ui="compose-cancel"]');

    // ---------- The composer: where it is, who posts ----------
    await go(`/people/${profile}`);
    const there = await until(ui('compose-open'), 8000);
    check(s, "the composer is on the member's own timeline, closed to one line", there && !(await js(`!!${ui('compose-form')}`)), await textOf('[data-ui="compose-open"]'));
    await clickOn('[data-ui="compose-open"]');
    await until(ui('editor-text'));
    const who = await textOf('[data-ui="compose-who"]');
    check(s, 'it opens with focus in the text, and names the profile that posts', (await js(`document.activeElement === ${ui('editor-text')}`)) && who.includes(writer.name), { who, focus: await focused() });
    const role = await js(`(() => { const e = ${ui('editor-text')}; return [e.getAttribute('role'), e.getAttribute('aria-multiline'), !!e.getAttribute('aria-label'), ${ui('editor')}.querySelector('[role=toolbar]').getAttribute('aria-label') !== null]; })()`);
    check(s, 'the editor is a labelled multi-line textbox with a labelled toolbar', role[0] === 'textbox' && role[1] === 'true' && role[2] && role[3], role);

    // ---------- A refused post: the field says why ----------
    await clickOn('[data-ui="compose-submit"]');
    await until(q('[data-ui="field-error"][data-field="body_html"]'), 6000);
    const refused = await js(`(() => { const e = ${ui('editor-text')}; const err = document.querySelector('[data-ui="field-error"][data-field="body_html"]'); return { words: err?.textContent.trim(), invalid: e.getAttribute('aria-invalid'), described: e.getAttribute('aria-describedby') === err?.id, alert: err?.getAttribute('role'), focus: document.activeElement === e }; })()`);
    check(s, 'an empty post is refused at the text, in the catalog’s words, with focus there', fieldSaid(refused.words, 'empty') && refused.invalid === 'true' && refused.described && refused.alert === 'alert' && refused.focus, refused);
    check(s, 'a refused post posts nothing', (await timeline()).items.length === 0);

    // ---------- Writing: marks, a paste, a mention ----------
    await js(`${ui('editor-text')}.focus()`);
    await typeText('Plain ');
    await clickOn('[data-ui="editor-bold"]');
    const boldOn = await js(`${ui('editor-bold')}.getAttribute('aria-pressed')`);
    await typeText('bold');
    await clickOn('[data-ui="editor-bold"]');
    await typeText(' ');
    await clickOn('[data-ui="editor-italic"]');
    await typeText('italic');
    await clickOn('[data-ui="editor-italic"]');
    await typeText(' ');
    await clickOn('[data-ui="editor-strike"]');
    await typeText('struck');
    await clickOn('[data-ui="editor-strike"]');
    await typeText(' ');
    check(s, 'a mark’s button is a toggle that says when it is on', boldOn === 'true' && (await js(`${ui('editor-bold')}.getAttribute('aria-pressed')`)) === 'false', boldOn);
    check(s, 'no error stays once the text changes', (await count('[data-ui="field-error"]')) === 0);

    // A paste with markup: only its plain text is taken.
    await js(`(() => { const data = new DataTransfer(); data.setData('text/html', '<img src=x onerror="window.__xss=1"><b onclick="window.__xss=2">pasted markup</b><script>window.__xss=3</script>'); data.setData('text/plain', 'pasted <i>words</i> '); ${ui('editor-text')}.dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true })); })()`);
    await sleep(100);
    const pasted = await js(`(() => { const e = ${ui('editor-text')}; return { text: e.textContent, images: e.querySelectorAll('img, script, [onclick]').length, xss: window.__xss ?? null }; })()`);
    check(s, 'pasted markup is taken as its plain text: no element of it reaches the editor', pasted.text.includes('pasted <i>words</i>') && pasted.images === 0 && pasted.xss === null, pasted);

    // A link: its address checked, then the selected words linked.
    await typeText('linked');
    await js(`(() => { const sel = getSelection(); const node = sel.anchorNode; const r = document.createRange(); r.setStart(node, sel.anchorOffset - 6); r.setEnd(node, sel.anchorOffset); sel.removeAllRanges(); sel.addRange(r); })()`);
    await clickOn('[data-ui="editor-link"]');
    await until(q('[data-ui="editor-link-form"] input'));
    await typeText('javascript:alert(1)');
    await key('Enter');
    const badLink = await js(`${q('[data-ui="editor-link-form"] input')}?.getAttribute('aria-invalid')`);
    await js(`${q('[data-ui="editor-link-form"] input')}.select()`);
    await typeText('example.com/page');
    await key('Enter');
    const link = await js(`${ui('editor-text')}.querySelector('a')?.getAttribute('href')`);
    check(s, 'a link takes a web address only: a script’s is refused at the field', badLink === 'true' && link === 'https://example.com/page', { badLink, link });
    await js(`(() => { const sel = getSelection(); sel.selectAllChildren(${ui('editor-text')}); sel.collapseToEnd(); })()`);
    await key('Enter');

    // A mention: people who match are offered, and Enter takes one.
    await typeText(`@${readerHandle.slice(0, 10)}`);
    const offered = await until(`${ui('editor-people')}?.querySelector('[role=option]')`, 6000);
    const combo = await js(`(() => { const e = ${ui('editor-text')}; return [e.getAttribute('aria-controls') === ${ui('editor-people')}?.id, !!document.getElementById(e.getAttribute('aria-activedescendant'))]; })()`);
    await key('Enter');
    await sleep(100);
    const mentioned = await js(`${ui('editor-text')}.textContent`);
    check(s, 'typing @ and a name offers people, and Enter writes the handle', offered && combo[0] && combo[1] && new RegExp(`@${readerHandle}[ \u00a0]$`).test(mentioned) && !(await js(`!!${ui('editor-people')}`)), { offered, combo, mentioned: mentioned.slice(-40) });

    // ---------- The draft: kept per profile, back after a reload ----------
    await sleep(700);
    const kept = await js(`JSON.parse(localStorage.getItem(${JSON.stringify(draftKey)}) ?? 'null')`);
    check(s, 'what is written is kept in this browser, under the account and profile', !!kept && kept.html.includes('<strong>bold</strong>') && kept.html.includes('<em>italic</em>') && kept.html.includes('<s>struck</s>'), kept?.html);
    await go(`/people/${profile}`);
    await until(ui('compose-open'), 8000);
    const line = await js(`({ text: ${ui('compose-open')}.textContent, draft: 'draft' in ${ui('compose-open')}.dataset, open: !!${ui('compose-form')} })`);
    check(s, 'after a reload the composer is the line it always is, with the start of the draft in it', line.text.startsWith('Plain bold italic struck') && line.draft && !line.open, line);
    await clickOn('[data-ui="compose-open"]');
    await until(ui('editor-text'), 8000);
    const back = await js(`({ text: ${ui('editor-text')}?.textContent ?? '', strong: ${ui('editor-text')}?.querySelector('strong')?.textContent, note: ${ui('compose-restored')}?.getAttribute('role') })`);
    check(s, 'pressed, it opens with the draft, and says so', back.text.includes('Plain bold italic struck') && back.strong === 'bold' && back.note === 'status', back);

    // ---------- Attachments: progress, a failure and Try again, removal ----------
    let failedOnce = 0;
    let stop = await intercept([{ urlPattern: '*/api/v1/uploads' }], (p) => (failedOnce++ === 0 ? void send('Fetch.failRequest', { requestId: p.requestId, errorReason: 'ConnectionReset' }) : go_on(p)));
    await attach(picture);
    await until(`${q('[data-ui="compose-file"]')}?.dataset.state === 'failed'`, 8000);
    const failedRow = await js(`(() => { const r = ${q('[data-ui="compose-file"]')}; return { state: r?.dataset.state, name: r?.querySelector('.composer-file-title')?.textContent, error: r?.querySelector('[data-ui="file-error"]')?.textContent.trim(), retry: !!r?.querySelector('[data-ui="file-retry"]') }; })()`);
    check(s, 'an upload that failed says so at its row and offers to try again', failedRow.state === 'failed' && failedRow.name === 'e2e picture.png' && said(failedRow.error, 'web.problem.network') && failedRow.retry, failedRow);
    await clickOn('[data-ui="file-retry"]');
    const ready = await until(`${q('[data-ui="compose-file"]')}?.dataset.state === 'ready'`, 10000);
    await stop();
    check(s, 'Try again uploads it', ready && failedOnce === 2, { ready, requests: failedOnce });
    const uploads = sent.filter((r) => r.method === 'POST' && r.url.endsWith('/api/v1/uploads'));
    check(s, 'uploads go to this origin’s API, with the CSRF token and no Idempotency-Key', uploads.length >= 2 && uploads.every((r) => r.url.startsWith(t.BASE) && (r.headers['x-csrf-token'] ?? r.headers['X-CSRF-Token']) && !(r.headers['idempotency-key'] ?? r.headers['Idempotency-Key'])), uploads.map((r) => r.url));
    // A second one, held on its way so its progress shows, then taken off.
    let heldUpload = null;
    stop = await intercept([{ urlPattern: '*/api/v1/uploads' }], (p) => (heldUpload = p.requestId));
    await attach(picture);
    await until(`document.querySelectorAll('[data-ui="compose-file"]').length === 2`, 4000);
    const progress = await js(`(() => { const p = document.querySelectorAll('[data-ui="compose-file"]')[1]?.querySelector('progress'); return p ? [p.getAttribute('max'), !!p.getAttribute('aria-label')] : null; })()`);
    await clickOn('[data-ui="compose-submit"]');
    const waits = await until(ui('compose-waiting'), 3000);
    check(s, 'an upload on its way shows its progress, and the post waits for it', progress?.[0] === '100' && progress[1] && waits && (await timeline()).items.length === 0, { progress, waits });
    await clickOn('[data-ui="compose-file"]:nth-child(2) [data-ui="file-remove"]');
    if (heldUpload) await send('Fetch.failRequest', { requestId: heldUpload, errorReason: 'Aborted' }).catch(() => {});
    await stop();
    check(s, 'an attachment taken off is gone, and focus goes to Attach', (await count('[data-ui="compose-file"]')) === 1 && (await js(`document.activeElement === ${ui('compose-attach')}`)), await focused());

    // ---------- A poll, refused at its field, then filled in ----------
    await clickOn('[data-ui="compose-poll-toggle"]');
    await until(ui('poll-question'));
    await typeText('Tea or coffee?');
    await js(`document.querySelectorAll('[data-ui="poll-option"]')[0].focus()`);
    await typeText('Tea');
    await clickOn('[data-ui="compose-submit"]');
    await until(q('[data-ui="field-error"][data-field="poll.options"]'), 6000);
    const pollError = await js(`({ words: ${q('[data-ui="field-error"][data-field="poll.options"]')}?.textContent.trim(), focus: document.activeElement?.dataset.ui })`);
    check(s, 'a poll with one answer is refused at the answers, and focus goes there', fieldSaid(pollError.words, 'invalid_count') && pollError.focus === 'poll-option', pollError);
    await js(`document.querySelectorAll('[data-ui="poll-option"]')[1].focus()`);
    await typeText('Coffee');

    await shot('compose-1280-light');

    // ---------- Posting: the answer is dropped once, and the post is made once ----------
    const before = sent.length;
    let dropped = 0;
    stop = await intercept([{ urlPattern: '*/api/v1/feed-posts', requestStage: 'Response' }], (p) => (p.request.method === 'POST' && dropped++ === 0 ? void send('Fetch.failRequest', { requestId: p.requestId, errorReason: 'ConnectionReset' }) : go_on(p)));
    await clickOn('[data-ui="compose-submit"]');
    // The new card comes where the button was: a pointer left there asks for its page early (member/ahead.ts).
    await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: 2, y: 2 });
    const posted = await until(`${q(card)}`, 12000);
    await stop();
    const posts = sent.slice(before).filter((r) => r.method === 'POST' && r.url.endsWith('/api/v1/feed-posts'));
    const keys = posts.map((r) => r.headers['idempotency-key'] ?? r.headers['Idempotency-Key']);
    const made = (await timeline()).items;
    check(s, 'a post whose answer was dropped is sent again with the same Idempotency-Key, and posted once', posted && posts.length === 2 && !!keys[0] && keys[0] === keys[1] && made.length === 1, { requests: posts.length, sameKey: keys[0] === keys[1], posts: made.length });
    const post = made[0];
    const html = post?.object.card.body_html ?? '';
    check(
        s,
        'the server kept every mark as the editor wrote it',
        ['<strong>bold</strong>', '<em>italic</em>', '<s>struck</s>', '<a href="https://example.com/page"', `@${readerHandle}`, 'pasted &lt;i&gt;words&lt;/i&gt;'].every((x) => html.includes(x)) && !/<img|<script|onclick/.test(html),
        html,
    );
    check(s, 'the post has its attachment and its poll', post?.object.media.length === 1 && post.object.media[0].original_name === 'e2e picture.png' && post.object.poll?.options.length === 2, { media: post?.object.media.length, poll: post?.object.poll?.question });
    const shown = await js(`(() => { const c = ${q(card)}; return { first: !!c && c.parentElement === ${q(`${feed} .feed-list`)}.firstElementChild, strong: c?.querySelector('.item-body strong')?.textContent, image: !!c?.querySelector('.pictures img')?.getAttribute('src'), poll: c?.querySelector('[data-ui="poll"] .poll-question')?.textContent, closed: !${ui('compose-form')} && !!${ui('compose-open')}, draft: localStorage.getItem(${JSON.stringify(draftKey)}) }; })()`);
    check(s, 'it shows on top of the feed at once, as the feed\'s own card with its picture and its poll; the composer closes, and the draft is gone', shown.first && shown.strong === 'bold' && shown.image && shown.poll === 'Tea or coffee?' && shown.closed && shown.draft === null, shown);
    check(s, 'nothing was asked for to show it: the list took what the composer was answered', sent.slice(before).filter((r) => r.method === 'GET' && /\/api\/v1\/(profiles\/[^/]+\/timeline|feeds\/|layout\/)/.test(r.url)).length === 0, sent.slice(before).filter((r) => r.method === 'GET').map((r) => r.url));
    await until(`[...document.querySelectorAll('[data-ui="toast"]')].length > 0`, 4000);
    const toast = await js(`[...document.querySelectorAll('[data-ui="toast"]')].map((e) => e.textContent.trim()).join(' | ')`);
    check(s, 'a toast says it was posted', toast.includes(words['web.compose.posted']), toast);

    // ---------- Editing and deleting one's own post ----------
    await menu(card, 'edit');
    await until(`${q(`${card} [data-ui="editor-text"]`)}`, 8000);
    const editorHas = await js(`${q(`${card} [data-ui="editor-text"]`)}.querySelector('strong')?.textContent`);
    await js(`(() => { const e = ${q(`${card} [data-ui="editor-text"]`)}; e.focus(); const sel = getSelection(); sel.selectAllChildren(e); sel.collapseToEnd(); })()`);
    await typeText(' Edited.');
    await clickOn(`${card} [data-ui="compose-submit"]`);
    const edited = await until(`${q(`${card} .item-body`)}?.textContent.includes('Edited.')`, 8000);
    const serverEdited = (await timeline()).items[0].object.card.text.includes('Edited.');
    check(s, 'Edit opens the post’s text in the editor in place; saved, the card and the server have the new text', editorHas === 'bold' && edited && serverEdited && !(await js(`!!${q(`${card} [data-ui="editor-text"]`)}`)), { editorHas, edited, serverEdited });
    check(s, 'after an edit focus is back on the card’s menu', (await js(`document.activeElement?.dataset.ui`)) === 'menu-trigger', await focused());

    await menu(card, 'delete');
    await until(ui('delete-confirm'), 6000);
    const asked = await js(`({ focus: document.activeElement?.dataset.ui, dialog: !!document.querySelector('[role=dialog], [role=alertdialog]') })`);
    await key('Escape');
    await until(`!${ui('delete-confirm')}`, 4000);
    check(s, 'Delete asks first, with focus on Cancel; Escape gives up and the post stays', asked.focus === 'delete-cancel' && asked.dialog && (await count(card)) === 1 && (await timeline()).items.length === 1, asked);
    await menu(card, 'delete');
    await until(ui('delete-confirm'), 6000);
    await clickOn('[data-ui="delete-confirm"]');
    const left = await until(`document.querySelectorAll(${JSON.stringify(card)}).length === 0`, 8000);
    check(s, 'confirmed, the post leaves the open feed and the server', left && (await timeline()).items.length === 0, { left });

    // ---------- The item's page: the bar ----------
    const a = await api('POST', '/feed-posts', { body_html: '<p>A post to talk under</p>' }, writer.token);
    const item = a.object.id;
    const social = () => api('GET', `/content/${item}/social`, undefined, writer.token);
    await go(`/feed-posts/${item}`);
    await until(`${ui('item-view')}?.dataset.whole !== undefined && ${ui('thread')}`, 8000);
    const bar = `[data-ui="item-view"] [data-ui="item-bar"]`;
    const react = `${bar} [data-ui="react"]`;
    const group = await js(`(() => { const b = ${q(bar)}; return [b.getAttribute('role'), !!b.getAttribute('aria-label'), ${q(react)}.getAttribute('aria-pressed')]; })()`);
    await js(`${q(react)}.focus()`);
    await key('Enter');
    const reacted = await until(`${q(react)}.getAttribute('aria-pressed') === 'true' && ${q(`${bar} [data-ui="react-count"]`)}?.textContent.trim() === '1'`, 6000);
    await until(`${q(react)}.getAttribute('aria-busy') !== 'true'`, 6000);
    const one = (await social()).stats.reactions;
    check(s, 'the bar is a named group; Enter on the reaction reacts, and the count follows the server', group[0] === 'group' && group[1] && group[2] === 'false' && reacted && one === 1, { group, reacted, server: one });
    await key('Enter');
    const unreacted = await until(`${q(react)}.getAttribute('aria-pressed') === 'false' && !${q(`${bar} [data-ui="react-count"]`)}`, 6000);
    await until(`${q(react)}.getAttribute('aria-busy') !== 'true'`, 6000);
    check(s, 'pressed again, the reaction is taken away and the count with it', unreacted && (await social()).stats.reactions === 0, { unreacted });

    // The other kinds, over the page: by keyboard.
    const picker = ui('react-kinds');
    const idle = () => until(`${q(react)}.getAttribute('aria-busy') !== 'true'`, 6000);
    await js(`${q(react)}.focus()`);
    await key('ArrowDown');
    await until(`${picker} && document.activeElement?.dataset.kind`, 4000);
    const firstKind = await js(`document.activeElement?.dataset.kind`);
    await key('ArrowRight');
    const secondKind = await js(`document.activeElement?.dataset.kind`);
    await key('Enter');
    const loved = await until(`${q(react)}.dataset.kind === 'love' && ${q(react)}.getAttribute('aria-pressed') === 'true' && !${picker}`, 6000);
    await idle();
    const mine = (await social()).mine.reaction;
    check(s, 'ArrowDown on the reaction opens the others, focus goes into them, an arrow moves it, and one is chosen', firstKind === 'like' && secondKind === 'love' && loved && mine === 'love', { firstKind, secondKind, mine, focus: await focused() });
    await js(`${q(react)}.focus()`);
    await key('ArrowUp');
    const onGiven = await until(`${picker} && document.activeElement?.dataset.kind === 'love'`, 4000);
    await key('Escape');
    const shut = await until(`!${picker}`, 3000);
    check(s, 'opened again, focus is on the one given; Escape closes them and gives focus back to the button', onGiven && shut && (await js(`document.activeElement === ${q(react)}`)), { onGiven, shut, focus: await focused() });

    // By pointer: resting on the button opens them, passing over it doesn't, and nothing in the bar moves.
    const middle = (sel) => js(`(() => { const e = ${q(sel)}; e.scrollIntoView({ block: 'center' }); const r = e.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
    const mouse = (type, [x, y], more = {}) => send('Input.dispatchMouseEvent', { type, x, y, ...more });
    const boxes = () => js(`JSON.stringify([...${q(bar)}.querySelectorAll('button, a')].filter((e) => !e.closest('[data-ui="react-kinds"]')).map((e) => { const r = e.getBoundingClientRect(); return [r.x, r.y, r.width, r.height].map(Math.round); }))`);
    const away = [5, 5];
    await js(`document.activeElement?.blur()`);
    await mouse('mouseMoved', away);
    const at = await middle(react);
    const still = await boxes();
    await mouse('mouseMoved', at);
    await sleep(150);
    await mouse('mouseMoved', away);
    await sleep(700);
    check(s, 'a pointer passing over the reaction opens nothing', !(await js(`!!${picker}`)));
    await mouse('mouseMoved', at);
    await sleep(150);
    const early = await js(`!!${picker}`);
    const rested = await until(picker, 3000);
    const during = await boxes();
    const over = await js(`(() => { const p = ${picker}?.getBoundingClientRect(), b = ${q(react)}.getBoundingClientRect(); return p && { above: p.bottom <= b.top, near: b.top - p.bottom < 16, in: p.left >= 0 && p.right <= innerWidth }; })()`);
    const unfocused = await js(`!${picker}?.contains(document.activeElement)`);
    check(s, 'resting on it opens the others over the page, after a moment, and the bar stays as it was, focus where it was', !early && rested && during === still && over?.above && over.near && over.in && unfocused, { early, rested, still, during, over, unfocused });
    // On the way to one of them it stays; chosen, it is given and the bar closes.
    const wow = await middle('[data-ui="react-kinds"] [data-kind="wow"]');
    for (const f of [0.3, 0.6, 1]) await mouse('mouseMoved', [at[0] + (wow[0] - at[0]) * f, at[1] + (wow[1] - at[1]) * f]);
    await sleep(500);
    const stayed = await js(`!!${picker}`);
    await mouse('mousePressed', wow, { button: 'left', clickCount: 1 });
    await mouse('mouseReleased', wow, { button: 'left', clickCount: 1 });
    const wowed = await until(`${q(react)}.dataset.kind === 'wow' && !${picker}`, 6000);
    await idle();
    check(s, 'it stays while the pointer goes to it, and a press gives that reaction', stayed && wowed && (await social()).mine.reaction === 'wow', { stayed, wowed });
    await mouse('mouseMoved', away);
    await sleep(100);
    await mouse('mouseMoved', at);
    const reopened = await until(picker, 3000);
    await mouse('mouseMoved', away);
    check(s, 'it closes a moment after the pointer leaves', reopened && (await until(`!${picker}`, 3000)), { reopened });
    // The page has been open long enough for its own view to be counted, and was read again after the reaction.
    const put = await js(`(() => { const r = ${q(react)}.getBoundingClientRect(); return { y: r.y + r.height / 2, counts: !!document.querySelector('[data-ui="item-view"] [data-ui="item-counts"]') }; })()`);
    check(s, 'the actions stay where they were once the viewer’s own view is counted: no line comes in above them', Math.abs(put.y - at[1]) < 1, { was: at[1], ...put });

    // By touch: a long press opens them and its lift takes nothing back; a tap is a press.
    const touch = (type, point) => send('Input.dispatchTouchEvent', { type, touchPoints: point ? [{ x: point[0], y: point[1] }] : [] });
    await touch('touchStart', at);
    const heldOpen = await until(picker, 3000);
    await touch('touchEnd');
    await sleep(400);
    const afterLift = await js(`({ open: !!${picker}, kind: ${q(react)}.dataset.kind })`);
    check(s, 'a long press opens them, and lifting the finger neither closes them nor takes the reaction back', heldOpen && afterLift.open && afterLift.kind === 'wow', { heldOpen, ...afterLift });
    await clickOn('[data-ui="react-kinds"] [data-kind="love"]');
    await until(`${q(react)}.dataset.kind === 'love' && !${picker}`, 6000);
    await idle();
    await mouse('mouseMoved', away);

    // A refusal: what was shown comes back, and a toast says why.
    stop = await intercept([{ urlPattern: `*/api/v1/content/${item}/reaction` }], (p) => problem(p, 403, 'permission_denied'));
    await js(`document.querySelectorAll('[data-ui="toast"]').length`);
    await clickOn(react);
    await until(`${q(react)}.getAttribute('aria-busy') !== 'true'`, 6000);
    await stop();
    const rolled = await js(`({ pressed: ${q(react)}.getAttribute('aria-pressed'), kind: ${q(react)}.dataset.kind, count: ${q(`${bar} [data-ui="react-count"]`)}?.textContent.trim() })`);
    await until(`[...document.querySelectorAll('[data-ui="toast"]')].some((e) => e.textContent.includes(${JSON.stringify(words['problem.permission_denied'])}))`, 4000);
    const why = await js(`[...document.querySelectorAll('[data-ui="toast"]')].some((e) => e.textContent.includes(${JSON.stringify(words['problem.permission_denied'])}))`);
    check(s, 'a refused reaction is taken back to what it was, and a toast says why', rolled.pressed === 'true' && rolled.kind === 'love' && rolled.count === '1' && why && (await social()).mine.reaction === 'love', { ...rolled, why });

    await reactionChecks(t, { react, picker, item, middle, mouse, touch, away, idle, q, intercept, go_on, social });

    // One style for them all: the same height, corners and edge.
    const looks = await js(`JSON.stringify([...${q(bar)}.querySelectorAll('.button-group.pill, .button.pill')].map((e) => { const c = getComputedStyle(e), r = e.getBoundingClientRect(); return [r.height, parseFloat(c.borderTopLeftRadius) >= r.height / 2, [c, getComputedStyle(e, '::after')].some((x) => x.borderTopWidth === '1px')]; }))`);
    const drawn = JSON.parse(looks);
    check(s, 'every action of the bar is a bordered pill of one height', drawn.length >= 5 && drawn.every((d) => d[0] === drawn[0][0] && d[1] && d[2]), drawn);

    // Save and repost.
    await clickOn(`${bar} [data-ui="favorite"]`);
    const saved = await until(`${q(`${bar} [data-ui="favorite"]`)}.getAttribute('aria-pressed') === 'true' && ${q(`${bar} [data-ui="favorite"]`)}.getAttribute('aria-busy') !== 'true'`, 6000);
    check(s, 'Save marks the item, here and on the server', saved && (await social()).mine.favorite === true, { saved });
    await clickOn(`${bar} [data-ui="repost"]`);
    const reposted = await until(`${q(`${bar} [data-ui="repost"]`)}.getAttribute('aria-pressed') === 'true' && ${q(`${bar} [data-ui="repost-count"]`)}?.textContent.trim() === '1' && ${q(`${bar} [data-ui="repost"]`)}.getAttribute('aria-busy') !== 'true'`, 6000);
    const repostsNow = (await social()).stats.reposts;
    await clickOn(`${bar} [data-ui="repost"]`);
    const undone = await until(`${q(`${bar} [data-ui="repost"]`)}.getAttribute('aria-pressed') === 'false' && ${q(`${bar} [data-ui="repost"]`)}.getAttribute('aria-busy') !== 'true'`, 6000);
    check(s, 'Repost reposts and counts; pressed again, the repost is undone', reposted && repostsNow === 1 && undone && (await social()).stats.reposts === 0, { reposted, repostsNow, undone });
    await clickOn(`${bar} [data-ui="menu-trigger"]`);
    await until(q('[data-ui="menu-item"]'), 4000);
    const own = await js(`[...document.querySelectorAll('[data-ui="menu-item"]')].map((e) => e.dataset.value)`);
    await key('Escape');
    check(s, 'one’s own item offers Edit and Delete, and no Report', own.join() === 'edit,delete', own);

    // ---------- Comments ----------
    const comments = () => api('GET', `/content/${item}/comments`, undefined, writer.token);
    const box = '[data-ui="comment-box"]';
    // Optimistic: shown while the request is still on its way.
    let heldComment = null;
    stop = await intercept([{ urlPattern: `*/api/v1/content/${item}/comments` }], (p) => (p.request.method === 'POST' && !heldComment ? (heldComment = p.requestId) : go_on(p)));
    await js(`${q(`${box} textarea`)}.focus()`);
    await typeText('First comment');
    await clickOn(`${box} [data-ui="comment-box-submit"]`);
    await until(`${q('[data-ui="comment"][data-pending]')}`, 4000);
    const pending = await js(`({ rows: document.querySelectorAll('[data-ui="comment"]').length, busy: ${q('[data-ui="comment"][data-pending]')}?.getAttribute('aria-busy'), body: ${q('[data-ui="comment"] [data-ui="comment-body"]')}?.textContent, box: ${q(`${box} textarea`)}.value, empty: !!${ui('thread-empty')} })`);
    check(s, 'a comment shows at once, marked as being sent, before the server answers', pending.rows === 1 && pending.busy === 'true' && pending.body.includes('First comment') && pending.box === '' && !pending.empty && (await comments()).items.length === 0, pending);
    await send('Fetch.continueRequest', { requestId: heldComment });
    await stop();
    const settled = await until(`${q('[data-ui="comment"]')} && !${q('[data-ui="comment"][data-pending]')} && ${q('[data-ui="comment"]')}.id.startsWith('comment-')`, 8000);
    const first = (await comments()).items[0];
    check(s, 'the server’s answer takes its place: one comment, with its id', settled && (await count('[data-ui="comment"]')) === 1 && (await js(`${q('[data-ui="comment"]')}.id`)) === `comment-${first?.id}`, { settled, id: first?.id });

    // Refused: rolled back, the words back in the box, the reason at the box.
    await js(`(() => { const a = ${q(`${box} textarea`)}; a.value = 'x'.repeat(10001); a.focus(); })()`);
    await clickOn(`${box} [data-ui="comment-box-submit"]`);
    await until(`${q(`${box} [data-ui="field-error"]`)}`, 8000);
    const refusedComment = await js(`({ rows: document.querySelectorAll('[data-ui="comment"]').length, kept: ${q(`${box} textarea`)}.value.length, words: ${q(`${box} [data-ui="field-error"]`)}?.textContent.trim(), invalid: ${q(`${box} textarea`)}.getAttribute('aria-invalid'), focus: document.activeElement === ${q(`${box} textarea`)} })`);
    check(s, 'a refused comment is taken out again, its words are back in the box, and the box says why', refusedComment.rows === 1 && refusedComment.kept === 10001 && fieldSaid(refusedComment.words, 'too_long') && refusedComment.invalid === 'true' && refusedComment.focus && (await comments()).items.length === 1, refusedComment);
    await js(`${q(`${box} textarea`)}.value = ''`);

    // A reply, nested under its comment.
    const row = `#comment-${first.id}`;
    await clickOn(`${row} [data-ui="reply"]`);
    await until(`${q(`${row} [data-ui="reply-box"] textarea`)}`, 4000);
    const replyFocus = await js(`document.activeElement === ${q(`${row} [data-ui="reply-box"] textarea`)}`);
    await typeText('A reply <b>not bold</b>');
    await clickOn(`${row} [data-ui="reply-box-submit"]`);
    const replied = await until(`${q(`${row} [data-ui="replies"] [data-ui="comment"]:not([data-pending])`)}`, 8000);
    const nested = await js(`(() => { const r = ${q(`${row} [data-ui="replies"] [data-ui="comment"]`)}; return { body: r?.querySelector('[data-ui="comment-body"]')?.textContent, bold: !!r?.querySelector('b'), toggle: ${q(`${row} [data-ui="replies-toggle"]`)}?.getAttribute('aria-expanded'), top: document.querySelectorAll('[data-ui="comments"] > [data-ui="comment"]').length }; })()`);
    const serverReplies = (await api('GET', `/comments/${first.id}/replies`, undefined, writer.token)).items;
    check(s, 'a reply is written under its comment, nested as the API nests it, its markup shown as text', replyFocus && replied && nested.body.includes('<b>not bold</b>') && !nested.bold && nested.toggle === 'true' && nested.top === 1 && serverReplies.length === 1 && serverReplies[0].parent_id === first.id, nested);

    // Editing a comment.
    const reply = `#comment-${serverReplies[0].id}`;
    await menu(`${reply} > .thread-comment`, 'edit');
    await until(`${q(`${reply} [data-ui="comment-edit"] textarea`)}`, 4000);
    const editValue = await js(`${q(`${reply} [data-ui="comment-edit"] textarea`)}.value`);
    await js(`${q(`${reply} [data-ui="comment-edit"] textarea`)}.select()`);
    await typeText('A reply, edited');
    await clickOn(`${reply} [data-ui="comment-edit-submit"]`);
    const editedComment = await until(`${q(`${reply} [data-ui="comment-body"]`)}?.textContent.includes('A reply, edited')`, 8000);
    check(s, 'a comment is edited in place, starting from its words', editValue === 'A reply <b>not bold</b>' && editedComment && (await api('GET', `/comments/${first.id}/replies`, undefined, writer.token)).items[0].body === 'A reply, edited', { editValue, editedComment });

    // A reaction on a comment.
    await clickOn(`${row} > .thread-comment [data-ui="react"]`);
    const commentReacted = await until(`${q(`${row} > .thread-comment [data-ui="react-count"]`)}?.textContent.trim() === '1'`, 6000);
    // The count shows before the server has answered; the server is asked once the write has settled, as for the item above.
    await until(`${q(`${row} > .thread-comment [data-ui="react"]`)}.getAttribute('aria-busy') !== 'true'`, 6000);
    check(s, 'a comment takes a reaction, counted by the server', commentReacted && (await api('GET', `/content/${first.id}/social`, undefined, writer.token)).stats.reactions === 1, { commentReacted });

    // Deleting a comment that has a reply: its place stays, for the reply.
    const parent = await api('POST', `/content/${first.target_id}/comments`, { body: 'Soon gone' }, writer.token);
    const child = await api('POST', `/content/${first.target_id}/comments`, { body: 'Still here', parent_id: parent.id }, writer.token);
    const above = `#comment-${parent.id}`;
    await go(`${await js('location.pathname')}?kept=1#comment-${parent.id}`);
    await until(ui('thread'), 8000);
    await until(q(above), 8000);
    await menu(`${above} > .thread-comment`, 'delete');
    await until(ui('delete-confirm'), 6000);
    await clickOn('[data-ui="delete-confirm"]');
    await until(`${q(`${above} > .thread-comment [data-ui="comment-body"]`)}?.textContent.trim() === ${JSON.stringify(words['web.thread.deleted'])}`, 8000);
    await clickOn(`${above} > [data-ui="replies-toggle"]`);
    await until(q(`#comment-${child.id}`), 8000);
    const place = await js(`(() => { const r = ${q(above)}; return { says: r?.querySelector(':scope > .thread-comment [data-ui="comment-body"]')?.textContent.trim(), author: !!r?.querySelector(':scope > .thread-comment .author'), reply: r?.querySelector('#comment-${child.id} [data-ui="comment-body"]')?.textContent.trim() }; })()`);
    await menu(`#comment-${child.id} > .thread-comment`, 'delete');
    await until(ui('delete-confirm'), 6000);
    await clickOn('[data-ui="delete-confirm"]');
    const bothGone = await until(`!${q(above)}`, 8000);
    const inThread = (await api('GET', `/content/${first.target_id}/comments`, undefined, writer.token)).items.map((c) => c.id);
    check(s, 'a deleted comment with a reply keeps its place, saying so, and the reply; both go with the reply', place.says === words['web.thread.deleted'] && !place.author && place.reply === 'Still here' && bothGone && inThread.join() === first.id, { place, bothGone, inThread });
    if (!(await js(`!!${q(reply)}`))) await clickOn(`${row} > [data-ui="replies-toggle"]`);
    await until(q(reply), 8000);

    // Deleting a comment.
    await menu(`${reply} > .thread-comment`, 'delete');
    await until(ui('delete-confirm'), 6000);
    await clickOn('[data-ui="delete-confirm"]');
    const deletedReply = await until(`!${q(reply)}`, 8000);
    await sleep(300);
    check(s, 'a deleted comment leaves the thread and the server, and focus goes to the thread', deletedReply && (await api('GET', `/comments/${first.id}/replies`, undefined, writer.token)).items.length === 0 && (await js(`document.activeElement?.dataset.ui`)) === 'thread', await focused());

    // ---------- Another account's comment arrives live, without moving the reader ----------
    await until(`${ui('live')}?.textContent || true`, 100);
    const scrollBefore = await js(`scrollY`);
    await api('POST', `/content/${item}/comments`, { body: 'Hello from Yuri' }, reader.token);
    const arrived = await until(`${ui('thread-new')} || [...document.querySelectorAll('[data-ui="comment-body"]')].some((e) => e.textContent.includes('Hello from Yuri'))`, 12000);
    const waiting = await js(`({ button: !!${ui('thread-new')}, live: ${ui('thread-live')}?.getAttribute('role'), rows: document.querySelectorAll('[data-ui="comments"] > [data-ui="comment"]').length, scroll: scrollY })`);
    check(s, 'another account’s comment arrives without a reload; in view, it waits behind a button in a live region and nothing moves', arrived && waiting.button && waiting.live === 'status' && waiting.rows === 1 && waiting.scroll === scrollBefore, waiting);
    await shot('thread-1280-light');
    if (waiting.button) await clickOn('[data-ui="thread-new"]');
    const shownLive = await until(`[...document.querySelectorAll('[data-ui="comment-body"]')].some((e) => e.textContent.includes('Hello from Yuri'))`, 4000);
    check(s, 'pressed, it shows the new comment', shownLive && (await count('[data-ui="comments"] > [data-ui="comment"]')) === 2 && !(await js(`!!${ui('thread-new')}`)), { shownLive });
    const theirs = (await comments()).items.find((c) => c.body === 'Hello from Yuri');
    await clickOn(`#comment-${theirs.id} [data-ui="menu-trigger"]`);
    await until(q('[data-ui="menu-item"]'), 4000);
    const onTheirs = await js(`[...document.querySelectorAll('[data-ui="menu-item"]')].map((e) => e.dataset.value)`);
    await key('Escape');
    check(s, 'on one’s own item another’s comment can be deleted and reported, not edited', onTheirs.join() === 'delete,report', onTheirs);

    // ---------- 390 px and right-to-left ----------
    await viewport(390, 844);
    await go(`/feed-posts/${item}`);
    await until(ui('thread'), 8000);
    await clickOn(`${row} [data-ui="replies-toggle"]`).catch(() => {});
    const narrow = await js(`({ page: document.documentElement.scrollWidth <= innerWidth, bar: ${q(bar)}.getBoundingClientRect().right <= innerWidth, box: ${q(`${box} textarea`)}.getBoundingClientRect().right <= innerWidth })`);
    await shot('thread-390-light');
    check(s, 'at 390 px the item, its bar and the thread fit the screen', narrow.page && narrow.bar && narrow.box, narrow);
    await go(`/people/${profile}`);
    await until(ui('compose-open'), 8000);
    await clickOn('[data-ui="compose-open"]');
    await until(ui('compose-form'));
    const narrowComposer = await js(`({ page: document.documentElement.scrollWidth <= innerWidth, foot: [...${ui('compose-form')}.querySelectorAll('.composer-foot > *')].every((e) => e.getBoundingClientRect().right <= innerWidth + 0.5) })`);
    await shot('compose-390-light');
    check(s, 'at 390 px the open composer fits the screen', narrowComposer.page && narrowComposer.foot, narrowComposer);
    // The audience is a small select: its popup is as wide as its longest choice, each on one line, on the screen.
    await clickOn('[data-ui="compose-audience"] [data-ui="select-trigger"]');
    await until(`document.querySelector('[data-ui="select-popup"]:popover-open')`, 5000);
    const audiencePopup = await js(`(() => { const p = document.querySelector('[data-ui="select-popup"]:popover-open').getBoundingClientRect(); const t = document.querySelector('[data-ui="compose-audience"] [data-ui="select-trigger"]').getBoundingClientRect();
        const options = [...document.querySelectorAll('[data-ui="select-popup"]:popover-open [role=option]')].map((o) => ({ value: o.dataset.value, lines: (() => { const r = document.createRange(); r.selectNodeContents(o.querySelector('span')); return new Set([...r.getClientRects()].map((x) => Math.round(x.top))).size; })() }));
        return { left: p.left, right: p.right, width: p.width, trigger: t.width, options }; })()`);
    await shot('compose-audience-390-light');
    await key('Escape');
    await until(`!document.querySelector('[data-ui="select-popup"]:popover-open')`, 3000);
    check(s, 'at 390 px the audience popup is on the screen, at least as wide as its select, every choice on one line', audiencePopup.left >= 0 && audiencePopup.right <= 390 && audiencePopup.width >= audiencePopup.trigger - 0.5 && audiencePopup.options.length > 1 && audiencePopup.options.every((o) => o.lines <= 1), audiencePopup);
    await clickOn('[data-ui="compose-cancel"]');
    await viewport(1280, 800);
    await api('POST', `/content/${item}/comments`, { body: 'A reply to see nested', parent_id: first.id }, reader.token);
    await go(`/feed-posts/${item}`);
    await until(`${q(`${row} [data-ui="replies-toggle"]`)}`, 8000);
    await clickOn(`${row} [data-ui="replies-toggle"]`);
    await until(`${q(`${row} [data-ui="replies"] [data-ui="comment"]`)}`, 6000);
    const sides = async () => js(`(() => { const r = getComputedStyle(${q(`${row} [data-ui="replies"]`)}); return [r.paddingLeft, r.paddingRight]; })()`);
    const ltr = await sides();
    await js(`document.documentElement.dir = 'rtl'`);
    const rtl = await sides();
    await js(`document.documentElement.dir = 'ltr'`);
    check(s, 'replies are indented at the start edge: on the left, and on the right when the page is right-to-left', ltr[0] !== '0px' && ltr[1] === '0px' && rtl[0] === '0px' && rtl[1] !== '0px', { ltr, rtl });

    // ---------- One's own item deleted on its page: the page says so, and no list keeps it ----------
    const doomed = await api('POST', '/feed-posts', { body_html: '<p>Not for long</p>' }, writer.token);
    await go(`/people/${profile}`);
    await until(`${q(`${card}[data-item="${doomed.object.id}"]`)}`, 8000);
    await clickOn(`${card}[data-item="${doomed.object.id}"] a[href="/feed-posts/${doomed.object.id}"]`);
    await until(`location.pathname === '/feed-posts/${doomed.object.id}' && ${ui('item-view')}?.dataset.whole !== undefined`, 8000);
    await menu(bar, 'delete');
    await until(ui('delete-confirm'), 6000);
    await clickOn('[data-ui="delete-confirm"]');
    const goneHere = await until(ui('item-gone'), 8000);
    await js(`history.back()`);
    await until(`location.pathname === '/people/${profile}' && ${q(feed)}`, 8000);
    await sleep(300);
    const keptCard = await count(`${card}[data-item="${doomed.object.id}"]`);
    check(s, 'an item deleted on its own page becomes “no longer available”, and Back finds the feed without it', goneHere && keptCard === 0, { goneHere, keptCard, title: await textOf('main h1') });

    // ---------- A draft doesn't outlive a sign-out ----------
    await go(`/people/${profile}`);
    await until(ui('compose-open'), 8000);
    await clickOn('[data-ui="compose-open"]');
    await until(ui('editor-text'));
    await typeText('Something half written');
    await sleep(700);
    const draftThere = await js(`localStorage.getItem(${JSON.stringify(draftKey)}) !== null`);
    await clickOn(':is(.bar, .rail-foot) [data-ui="menu-trigger"]');
    await until(q('[data-ui="menu-item"][data-value="sign-out"]'), 4000);
    await clickOn('[data-ui="menu-item"][data-value="sign-out"]');
    await until(`!document.cookie.includes('una_csrf=')`, 8000);
    await sleep(200);
    const draftsLeft = await js(`Object.keys(localStorage).filter((k) => k.startsWith('una.draft.'))`);
    check(s, 'signing out removes what was being written from this browser', draftThere && draftsLeft.length === 0, { draftThere, draftsLeft });

    // ---------- Another member: no Edit or Delete, and the report ----------
    await signInAs(reader);
    await go(`/feed-posts/${item}`);
    await until(`${ui('item-view')}?.dataset.whole !== undefined && ${ui('thread')}`, 8000);
    await clickOn(`${bar} [data-ui="menu-trigger"]`);
    await until(q('[data-ui="menu-item"]'), 4000);
    const others = await js(`[...document.querySelectorAll('[data-ui="menu-item"]')].map((e) => e.dataset.value)`);
    check(s, 'someone else’s item offers Report alone', others.join() === 'report', others);
    await clickOn('[data-ui="menu-item"][data-value="report"]');
    await until(ui('report-form'), 6000);
    const reasons = await js(`[...${ui('report-form')}.querySelectorAll('input[name=reason]')].map((e) => e.value)`);
    const labelled = await js(`[...${ui('report-form')}.querySelectorAll('input[name=reason]')].every((e) => e.labels.length === 1) && !!${ui('report-form')}.querySelector('fieldset legend')`);
    await js(`${ui('report-form')}.querySelector('input[value=harassment]').click()`);
    await js(`${ui('report-form')}.querySelector('textarea').focus()`);
    await typeText('An e2e report');
    await clickOn('[data-ui="report-submit"]');
    const closed = await until(`!${ui('report-form')}`, 8000);
    check(s, 'a report gives una-rs’s reasons as labelled choices, and is sent', reasons.join() === 'spam,abuse,harassment,sexual,violence,illegal,misinformation,other' && labelled && closed, { reasons, closed });
    await menu(bar, 'report');
    await until(ui('report-form'), 6000);
    await clickOn('[data-ui="report-submit"]');
    await until(ui('report-error'), 6000);
    const again = await js(`({ words: ${ui('report-error')}?.textContent.trim(), alert: ${ui('report-error')}?.getAttribute('role'), open: !!${ui('report-form')} })`);
    check(s, 'a second report of the same item is refused in the dialog, in the catalog’s words: the first was kept', again.words === words['problem.already_reported'] && again.alert === 'alert' && again.open, again);
    await key('Escape');
    await until(`!${ui('report-form')}`, 4000);

    // ---------- A guest sees none of it ----------
    await clearSession();
    await go(`/feed-posts/${item}`);
    await until(q('.block-comments'), 8000);
    const guest = await js(`({ bars: document.querySelectorAll('[data-ui="item-bar"]').length, box: !!${q(box)}, composer: !!${ui('composer')}, comments: document.querySelectorAll('.comments > li').length })`);
    check(s, 'a guest sees the item and its comments, and nothing to write with', guest.bars === 0 && !guest.box && !guest.composer && guest.comments >= 1, guest);
}
