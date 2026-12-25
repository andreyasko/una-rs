// Stage 4d's browser checks (docs/web-member-profiles.md), run by
// scripts/e2e.mjs with its tools (`t`); `E2E_ONLY=profiles` runs them alone.
//
// The reader is the run's other member (Yuri), who follows the author (Mira,
// the run's first member) from the run's start; no account of its own (the
// run is at una-rs's ten sign-ups an hour) and one sign-in, the reader's.
// On the author's profile the reader follows and unfollows, asks to be a
// friend and, once the author has accepted through the API, ends the
// friendship after the question; mutes and unmutes; reports the profile,
// and a second report is refused in the dialog; blocks, which asks
// first and asks for the page again, and unblocks; opens every section
// (About, Content by kind, Followers, Following, Friends) by its address in
// the page, with Back between them and the timeline as it was left. On their
// own profile they edit in place: a refused handle says why at its field
// and keeps what was typed, a saved description shows at once, a picture
// is made the profile's and taken off again, and a cover is placed in its
// 16:9 frame first. The owner adds a site field of each type at stake, which
// Info shows in words; a value that can't be read, or half a range, is said
// at its field and nothing is sent; formatted text keeps its marks, and a
// choice can be taken back. The fields are removed again. On People they page the list
// and search it, and follow and unfollow someone from their row (the row
// menu's Follow, docs/web-frame.md, "Row actions"), whose rows on a
// profile's Following say the same. What the reader changes of their own
// is put back, and so is the follow, for the scenarios after these. They
// end signed out.
//
// Words are compared with the catalog the server serves (`t.words`).

import { crc32, deflateSync } from 'node:zlib';

/** A PNG `w` by `h`: of one colour, or its lower half of another (`below`). */
function png(w, h, rgb, below = rgb) {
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
    const row = (of) => Buffer.concat([Buffer.from([0]), Buffer.from(Array.from({ length: w * 3 }, (_, i) => of[i % 3]))]);
    const [top, bottom] = [row(rgb), row(below)];
    const raw = Buffer.concat(Array.from({ length: h }, (_, y) => (y < h / 2 ? top : bottom)));
    return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', head), chunk('IDAT', deflateSync(raw)), chunk('IEND', Buffer.alloc(0))]);
}

export async function profileChecks(t) {
    const { api, go, js, until, key, typeText, clickOn, check, ui, sleep, signInAs, clearSession, viewport, sent, send, words, focused, shot, pushPage, drawnAnew, admin, confirmed } = t;
    const s = 'profiles';
    const q = (selector) => `document.querySelector(${JSON.stringify(selector)})`;
    const count = (selector) => js(`document.querySelectorAll(${JSON.stringify(selector)}).length`);
    const textOf = (selector) => js(`${q(selector)}?.textContent.trim() ?? null`);
    const asked = (pattern, from) => sent.slice(from).filter((r) => pattern.test(r.url) && r.method === 'GET');
    const fill = (k, args) => words[k].replace(/\{(\w+)\}/g, (_, a) => args[a]);
    const menu = async (value) => {
        await clickOn('[data-ui="profile-header"] [data-ui="menu-trigger"]');
        await until(q(`[data-ui="menu-item"][data-value="${value}"]`), 4000);
        await clickOn(`[data-ui="menu-item"][data-value="${value}"]`);
    };
    const entries = async () => {
        await clickOn('[data-ui="profile-header"] [data-ui="menu-trigger"]');
        await until(q('[data-ui="menu-item"]'), 4000);
        const values = await js(`[...document.querySelectorAll('[data-ui="menu-item"]')].map((e) => e.dataset.value)`);
        await key('Escape');
        return values;
    };

    const reader = t.other;
    const author = t.member;
    const readerMe = await api('GET', '/me', undefined, reader.token);
    const readerId = readerMe.active_profile_id;
    const readerName = readerMe.profiles[0].display_name;
    const readerHandle = readerMe.profiles[0].handle;
    const authorMe = await api('GET', '/me', undefined, author.token);
    const authorId = authorMe.active_profile_id;
    const relation = async () => (await api('GET', `/profiles/${authorId}/connections`, undefined, reader.token)).viewer;
    /** Waits for una-rs to say `ok` of the reader's relation to the author. */
    const settled = async (ok, ms = 6000) => {
        for (const t0 = Date.now(); Date.now() - t0 < ms; await sleep(100)) if (ok(await relation())) return true;
        return false;
    };
    await api('PATCH', `/profiles/${authorId}`, { about: 'Writes the check’s posts.\nTwo lines.' }, author.token);
    if (!(await relation()).following) await api('POST', `/profiles/${authorId}/follow`, {}, reader.token);
    const followers = (await api('GET', `/profiles/${authorId}/connections`, undefined, reader.token)).followers;

    await viewport(1280, 800);
    await clearSession();
    await signInAs(reader);

    // ---------- Someone else's profile: the header ----------
    let mark = sent.length;
    // The old address: una-rs sends it on to the page of the profile's type.
    await go(`/profiles/${authorId}`);
    await until(`${ui('profile-follow')} && ${ui('feed-card')}`, 8000);
    check(s, 'a profile’s old address lands on its type’s page: /profiles/{id} is /people/{id}', (await js('location.pathname')) === `/people/${authorId}`, await js('location.pathname'));
    check(s, 'a member’s header on someone else’s profile: the name, Follow pressed for one they follow, Add friend, Message, the menu; no Edit', (await textOf('main h1')) === author.name && (await js(`${ui('profile-follow')}.getAttribute('aria-pressed')`)) === 'true' && (await textOf('[data-ui="profile-follow"]')) === words['web.profile.following'] && (await textOf('[data-ui="profile-friend"]')) === words['web.profile.friend.befriend'] && (await js(`${ui('profile-message')}?.getAttribute('href')`)) === `/messages/new?to=${authorId}` && !(await js(`!!${ui('profile-edit')}`)), await textOf('[data-ui="profile-actions"]'));
    const firstAsks = asked(/\/api\/v1\/profiles\//, mark).map((r) => r.url.replace(/^.*\/api\/v1/, ''));
    check(s, 'what the viewer may do is one request (the connections), and the timeline came with the page', firstAsks.length === 1 && firstAsks[0] === `/profiles/${authorId}/connections`, firstAsks);
    const navCounts = await js(`Object.fromEntries([...document.querySelectorAll('[data-ui="profile-sections"] a')].map((a) => [a.dataset.section, a.querySelector('[data-ui="profile-count"]')?.textContent ?? null]))`);
    check(s, 'the sections are links, the timeline current, with the counts of followers, following and friends', Object.keys(navCounts).join() === 'timeline,about,content,followers,following,friends' && navCounts.followers === String(followers) && (await js(`${q('[data-ui="profile-sections"] a[data-section="timeline"]')}.getAttribute('aria-current')`)) === 'page', navCounts);
    const menuOf = await entries();
    check(s, 'its menu: Share, Mute, Block and Report; no Unfriend for one who isn’t a friend, no Feature for a member', menuOf.join() === 'share,mute,block,report', menuOf);

    /** The header takes one press at a time (header.tsx's `busy`): until una-rs has answered the last, another does nothing. */
    const idle = () => until(`!document.querySelector('[data-ui="profile-actions"] [aria-disabled="true"]')`, 8000);

    // ---------- Follow ----------
    await clickOn('[data-ui="profile-follow"]');
    await until(`${ui('profile-follow')}.getAttribute('aria-pressed') === 'false'`, 4000);
    await idle();
    check(s, 'Unfollow: the toggle and the count change at once, focus stays on it, and una-rs agrees', (await js(`${ui('profile-follow')}.getAttribute('aria-pressed')`)) === 'false' && (await textOf('[data-ui="profile-sections"] a[data-section="followers"] [data-ui="profile-count"]')) === String(followers - 1) && (await js(`document.activeElement?.dataset.ui`)) === 'profile-follow' && !(await relation()).following, { focus: await focused(), api: await relation() });
    await idle();
    await key('Enter');
    await until(`${ui('profile-follow')}.getAttribute('aria-pressed') === 'true'`, 4000);
    await idle();
    check(s, 'and Follow again, by keyboard', (await relation()).following && (await textOf('[data-ui="profile-sections"] a[data-section="followers"] [data-ui="profile-count"]')) === String(followers), await relation());

    // ---------- Friends ----------
    await clickOn('[data-ui="profile-friend"]');
    await until(`${ui('profile-friend')}?.dataset.standing === 'sent'`, 4000);
    await idle();
    const requested = (await api('GET', '/me/friend-requests', undefined, author.token)).items.some((r) => r.profile.id === readerId);
    check(s, 'Add friend: the request is sent, the control says so and offers Cancel request, with focus on it', requested && (await textOf('[data-ui="profile-friend"]')) === words['web.profile.friend.cancel'] && (await textOf('[data-ui="profile-request"]')) === words['web.profile.request_sent'] && (await js(`document.activeElement?.dataset.ui`)) === 'profile-friend', { requested, focus: await focused() });
    await api('POST', `/profiles/${readerId}/friend`, {}, author.token);
    await go(`/people/${authorId}`);
    await until(`${ui('profile-friend')}?.dataset.standing === 'friends'`, 6000);
    check(s, 'accepted by the author: friends, and the menu offers Unfriend', (await textOf('[data-ui="profile-friend"]')) === words['web.profile.friends'] && (await entries()).includes('unfriend'), await textOf('[data-ui="profile-actions"]'));
    await menu('unfriend');
    await until(ui('profile-ask'), 6000);
    await sleep(300);
    check(s, 'Unfriend asks first, naming them, with focus on Cancel', (await textOf('[data-ui="prompt"] .ui-dialog-title')) === fill('web.profile.ask.unfriend', { name: author.name }) && (await js(`document.activeElement?.dataset.ui`)) === 'profile-ask-cancel', { title: await textOf('[data-ui="prompt"] .ui-dialog-title'), focus: await focused() });
    await key('Escape');
    await until(`!${ui('profile-ask')}`, 4000);
    await sleep(300);
    check(s, 'Escape gives up: still friends, focus back on the menu', (await relation()).friends && (await js(`document.activeElement?.dataset.ui`)) === 'menu-trigger', { focus: await focused() });
    await menu('unfriend');
    await until(ui('profile-ask-confirm'), 6000);
    await clickOn('[data-ui="profile-ask-confirm"]');
    await until(`${ui('profile-friend')}?.dataset.standing === 'none'`, 6000);
    await idle();
    const after = await relation();
    const toasted = await until(`document.body.textContent.includes(${JSON.stringify(fill('web.profile.done.unfriend', { name: author.name }))})`, 4000);
    check(s, 'confirmed: no longer friends, the follow stays, and a toast says so', !after.friends && after.following && toasted, { ...after, toasted });

    // ---------- Mute ----------
    await menu('mute');
    await settled((r) => r.muting);
    check(s, 'Mute from the menu: una-rs mutes, and the menu then offers Unmute', (await relation()).muting && (await entries()).includes('unmute'), await relation());
    await menu('unmute');
    await settled((r) => !r.muting);
    check(s, 'and Unmute', !(await relation()).muting, await relation());

    // ---------- Report (docs/api-shared.md, "Reports") ----------
    mark = sent.length;
    await menu('report');
    await until(ui('report-form'), 6000);
    const reportTitle = await textOf('[data-ui="prompt"] .ui-dialog-title');
    await js(`${ui('report-form')}.querySelector('input[value=harassment]').click()`);
    await js(`${ui('report-form')}.querySelector('textarea').focus()`);
    await typeText('An e2e report of a profile');
    await clickOn('[data-ui="report-submit"]');
    const reportClosed = await until(`!${ui('report-form')}`, 8000);
    const reportSent = sent.slice(mark).filter((r) => r.method === 'POST' && /\/api\/v1\/reports$/.test(r.url)).length;
    check(s, 'Report from the menu: the dialog items are reported with, sent once as a report of the profile, focus back on the menu', reportTitle === words['web.report.title'] && reportClosed && reportSent === 1 && (await js(`document.activeElement?.dataset.ui`)) === 'menu-trigger', { reportTitle, reportClosed, reportSent, focus: await focused() });
    await menu('report');
    await until(ui('report-form'), 6000);
    await clickOn('[data-ui="report-submit"]');
    await until(ui('report-error'), 6000);
    check(s, 'a second report of the profile is refused in the dialog, in the catalog’s words', (await textOf('[data-ui="report-error"]')) === words['problem.already_reported'], await textOf('[data-ui="report-error"]'));
    await key('Escape');
    await until(`!${ui('report-form')}`, 4000);

    // ---------- Block ----------
    mark = sent.length;
    await menu('block');
    await until(ui('profile-ask-confirm'), 6000);
    check(s, 'Block asks first, naming them', (await textOf('[data-ui="prompt"] .ui-dialog-title')) === fill('web.profile.ask.block', { name: author.name }), await textOf('[data-ui="prompt"] .ui-dialog-title'));
    await clickOn('[data-ui="profile-ask-confirm"]');
    await until(ui('profile-unblock'), 8000);
    // Unblock shows at once; the block is done once the page is asked for again and drawn without its sections.
    for (let i = 0; i < 80 && !(asked(/\/api\/v1\/layout\/resolve/, mark).length && !(await js(`!!${ui('profile-sections')}`))); i++) await sleep(100);
    await sleep(300);
    const blocked = {
        api: (await relation()).blocking,
        note: await textOf('[data-ui="profile-blocking"]'),
        sections: await js(`!!${ui('profile-sections')}`),
        feed: await count('[data-ui="feed-card"]'),
        page: asked(/\/api\/v1\/layout\/resolve/, mark).length,
        focus: await js(`document.activeElement?.dataset.ui`),
    };
    check(s, 'blocked: the page is asked for again and is the profile’s card alone, with Unblock and a note; focus on the menu', blocked.api && blocked.note === fill('web.profile.blocking', { name: author.name }) && !blocked.sections && blocked.feed === 0 && blocked.page === 1 && blocked.focus === 'menu-trigger', blocked);
    await clickOn('[data-ui="profile-unblock"]');
    await until(`${ui('profile-follow')} && ${ui('feed-card')}`, 8000);
    const unblocked = await relation();
    check(s, 'Unblock: the page is whole again; the follow the block ended stays ended, as una-rs has it', !unblocked.blocking && !unblocked.following && (await js(`${ui('profile-follow')}.getAttribute('aria-pressed')`)) === 'false', unblocked);
    await clickOn('[data-ui="profile-follow"]');
    await until(`${ui('profile-follow')}.getAttribute('aria-pressed') === 'true'`, 4000);
    await idle();

    // ---------- Sections ----------
    await js(`window.__kept = true`);
    const cardsBefore = await count('[data-ui="feed-card"]');
    mark = sent.length;
    await clickOn('[data-ui="profile-sections"] a[data-section="followers"]');
    await until(`${q('[data-ui="profile-list"][data-list="followers"] [data-ui="person"]')}`, 6000);
    const followersShown = {
        url: await js('location.pathname + location.search'),
        kept: await js('window.__kept === true'),
        reader: await js(`!!${q(`[data-ui="profile-list"] [data-ui="person"][data-id="${readerId}"]`)}`),
        timeline: await js(`${q('.profile-timeline')}?.hidden`),
        current: await js(`${q('[data-ui="profile-sections"] a[data-section="followers"]')}.getAttribute('aria-current')`),
        pages: asked(/\/api\/v1\/layout\/resolve/, mark).length,
        lists: asked(/\/api\/v1\/profiles\/[^/]+\/followers/, mark).length,
    };
    check(s, 'Followers: its address in the page, the reader listed, the timeline set aside, no page asked for, one list', followersShown.url === `/people/${authorId}/followers` && followersShown.kept && followersShown.reader && followersShown.timeline === true && followersShown.current === 'page' && followersShown.pages === 0 && followersShown.lists === 1, followersShown);
    await clickOn('[data-ui="profile-sections"] a[data-section="about"]');
    await until(ui('profile-about'), 6000);
    check(s, 'About: the profile’s own words as written, line breaks kept, and when it joined', (await js(`${q('[data-ui="profile-about"] .about')}?.innerText`)) === 'Writes the check’s posts.\nTwo lines.' && !!(await textOf('[data-ui="profile-joined"]')), await js(`${q('[data-ui="profile-about"]')}?.innerText`));
    await clickOn('[data-ui="profile-sections"] a[data-section="content"]');
    await until(`${q('[data-ui="profile-list"][data-list="posts"]')} && !${q('[data-ui="profile-list"][aria-busy]')}`, 6000);
    await sleep(200);
    // A card's picture links to its item too, hidden from assistive technology and out of the tab order: one link an item.
    // Each item's own link: a discussion's row also links to its replies (`#comments`), beside its votes.
    const shownLinks = (base) => js(`[...document.querySelectorAll('[data-ui="profile-list"] a[href^="/${base}/"]:not([aria-hidden="true"]):not([href*="#"])')].map((a) => a.getAttribute('href').split('/').pop())`);
    const theirPosts = (await api('GET', `/posts?author=${authorId}&limit=20`, undefined, reader.token)).items.map((x) => x.id);
    const postsShown = await shownLinks('posts');
    check(s, 'Content: posts first, the author’s as the posts module lists them with author=, one request', postsShown.join() === theirPosts.join() && asked(new RegExp(`/api/v1/posts\\?author=${authorId}`), mark).length === 1, { postsShown, theirPosts });
    await clickOn('[data-ui="profile-kinds"] a[data-kind="discussions"]');
    await until(`${q('[data-ui="profile-list"][data-list="discussions"]')} && !${q('[data-ui="profile-list"][aria-busy]')}`, 6000);
    await sleep(200);
    const theirDiscussions = (await api('GET', `/discussions?author=${authorId}&limit=20`, undefined, reader.token)).items.map((x) => x.id);
    const discussionsAt = `/people/${authorId}/content?kind=discussions`;
    check(s, 'a kind of content by its own address: discussions', (await js('location.pathname + location.search')) === discussionsAt && (await shownLinks('discussions')).join() === theirDiscussions.join(), { at: await js('location.pathname + location.search'), theirDiscussions });
    const theirFriends = (await api('GET', `/profiles/${authorId}/friends?limit=20`, undefined, reader.token)).items.length;
    await clickOn('[data-ui="profile-sections"] a[data-section="friends"]');
    await until(`${q('[data-ui="profile-list"][data-list="friends"]')} && !${q('[data-ui="profile-list"][aria-busy]')}`, 6000);
    await sleep(200);
    const friendsShown = theirFriends ? (await count('[data-ui="profile-list"] [data-ui="person"]')) === theirFriends : (await textOf('[data-ui="profile-list-empty"]')) === words['web.feed.empty'];
    check(s, 'Friends: as una-rs lists them, and with none, says there is nothing yet', friendsShown && !(await js(`!!${q(`[data-ui="profile-list"] [data-id="${readerId}"]`)}`)), { theirFriends, shown: await textOf('[data-ui="profile-section"]') });
    await js('history.back()');
    await until(`location.pathname + location.search === ${JSON.stringify(discussionsAt)} && ${q('[data-ui="profile-list"][data-list="discussions"]')}`, 6000);
    check(s, 'Back returns to the section before', (await js('location.pathname + location.search')) === discussionsAt, await js('location.pathname + location.search'));
    mark = sent.length;
    await clickOn('[data-ui="profile-sections"] a[data-section="timeline"]');
    await until(`!${ui('profile-section')} && !${q('.profile-timeline')}?.hidden`, 6000);
    check(s, 'Timeline: the feed as it was left, every card, nothing asked for', (await count('[data-ui="feed-card"]')) === cardsBefore && asked(/\/api\/v1\/(profiles|layout)\//, mark).length === 0 && (await js('location.pathname + location.search')) === `/people/${authorId}`, { cards: await count('[data-ui="feed-card"]'), cardsBefore, asked: asked(/\/api\/v1\//, mark).map((r) => r.url) });
    await shot('profile-other-1280');

    // ---------- One's own profile, edited in place ----------
    await go(`/people/${readerId}`);
    await until(ui('profile-edit'), 8000);
    check(s, 'on one’s own profile: Edit profile, and nothing to follow, befriend, block or report', !(await js(`!!${ui('profile-follow')} || !!${ui('profile-friend')} || !!${ui('profile-message')}`)) && (await entries()).join() === 'share', await textOf('[data-ui="profile-actions"]'));
    await clickOn('[data-ui="profile-edit"]');
    await until(`${q('[data-ui="profile-editor"] [name="display_name"]')}`, 8000);
    await sleep(200);
    const focusAtOpen = await js(`document.activeElement?.getAttribute('name')`);
    // Who sees the profile: the app's select; its choices are read from its popup, which Escape closes.
    await clickOn('[data-field="visible_to"] [data-ui="select-trigger"]');
    await until(`document.querySelector('[data-ui="select-popup"]:popover-open')`, 5000);
    const visibleChoices = await js(`[...document.querySelectorAll('[data-ui="select-popup"]:popover-open [role=option]')].map((o) => o.dataset.value).join()`);
    await key('Escape');
    await until(`!document.querySelector('[data-ui="select-popup"]:popover-open')`, 3000);
    const opened = {
        heading: await textOf('[data-ui="profile-editor"] h2'),
        focus: focusAtOpen,
        name: await js(`${q('[name="display_name"]')}.value`),
        handle: await js(`${q('[name="handle"]')}.value`),
        label: await textOf('[data-field="contactable_by"] label'),
        choices: visibleChoices,
    };
    check(s, 'Edit profile: the form under the header, focus in the name, the values as they are, the catalog’s words', opened.heading === words['web.profile.edit.title'] && opened.focus === 'display_name' && opened.name === readerName && opened.handle === readerHandle && opened.label === words['form.identity.contactable_by'] && opened.choices === 'public,members,followers,friends,private', opened);
    await js(`${q('[name="handle"]')}.focus(); ${q('[name="handle"]')}.select()`);
    await typeText('x');
    await js(`${q('[name="about"]')}.focus()`);
    await typeText('Reads the check.');
    await clickOn('[data-ui="profile-edit-save"]');
    await until(`${q('[data-field="handle"] [data-ui="field-error"]')}`, 6000);
    await sleep(200);
    const refused = {
        words: await textOf('[data-field="handle"] [data-ui="field-error"]'),
        focus: await js(`document.activeElement?.getAttribute('name')`),
        invalid: await js(`${q('[name="handle"]')}.getAttribute('aria-invalid')`),
        kept: [await js(`${q('[name="handle"]')}.value`), await js(`${q('[name="about"]')}.value`)],
        api: (await api('GET', `/profiles/${readerId}`, undefined, reader.token)).handle,
    };
    check(s, 'a handle una-rs refuses: why, at the field, in the catalog’s words; focus on it; what was typed kept; nothing saved', refused.words === words['web.problem.invalid_handle'] && refused.focus === 'handle' && refused.invalid === 'true' && refused.kept[0] === 'x' && refused.kept[1] === 'Reads the check.' && refused.api === readerHandle, refused);
    await js(`${q('[name="handle"]')}.focus(); ${q('[name="handle"]')}.select()`);
    await typeText(readerHandle);
    mark = sent.length;
    await clickOn('[data-ui="profile-edit-save"]');
    // The page is asked for again; focus comes back with it.
    await until(`!${ui('profile-editor')} && ${q('[data-ui="profile-header"] .page-head-about')} && document.activeElement?.dataset.ui === 'profile-edit'`, 8000);
    const patch = sent.slice(mark).filter((r) => r.method === 'PATCH');
    const saved = await api('GET', `/profiles/${readerId}`, undefined, reader.token);
    check(s, 'saved: only what changed is sent, the header shows it, focus is back on Edit profile', patch.length === 1 && saved.about === 'Reads the check.' && saved.handle === readerHandle && (await textOf('[data-ui="profile-header"] .page-head-about')) === 'Reads the check.' && (await js(`document.activeElement?.dataset.ui`)) === 'profile-edit', { patch: patch.length, about: saved.about, focus: await focused() });

    // A picture: made the profile's at once, and taken off.
    await clickOn('[data-ui="profile-edit"]');
    await until(`${ui('profile-avatar-pick')} && ${q('[data-ui="profile-editor"] [name="about"]')}`, 8000);
    // Changed meanwhile somewhere else (or here, by a picture): the stream says so, and the editor stays with what is written in it.
    await js(`${q('[data-ui="profile-editor"] [name="about"]')}.focus(); ${q('[data-ui="profile-editor"] [name="about"]')}.select()`);
    await typeText('Half written');
    await api('PATCH', `/profiles/${readerId}`, { about: 'From another device.' }, reader.token);
    // Back to the tab: what it holds is checked, and the newer copy comes.
    await js(`document.dispatchEvent(new Event('visibilitychange'))`);
    const wentAway = await until(`${q('[data-ui="profile-editor"] [name="about"]')}?.value !== 'Half written'`, 3000);
    check(s, 'a profile changed elsewhere while it is edited leaves the editor open, with what was written in it', !wentAway, await js(`${q('[data-ui="profile-editor"] [name="about"]')}?.value ?? null`));
    await clickOn('[data-ui="profile-edit-cancel"]');
    const caughtUp = await until(`!${ui('profile-editor')} && ${q('[data-ui="profile-header"] .page-head-about')}?.textContent === 'From another device.'`, 4000);
    check(s, 'and closed, the page shows what came meanwhile, focus back on Edit profile', caughtUp && (await js(`document.activeElement?.dataset.ui`)) === 'profile-edit', { caughtUp, focus: await focused() });
    // A page of other blocks isn't put in place: it waits for the editor, and is drawn anew once that is closed.
    await clickOn('[data-ui="profile-edit"]');
    await until(q('[data-ui="profile-editor"] [name="about"]'), 8000);
    await pushPage(`/people/${readerId}`, 'timeline.post');
    const tooSoon = await drawnAnew(1500);
    await clickOn('[data-ui="profile-edit-cancel"]');
    const anew = await drawnAnew(6000);
    await until(`document.activeElement?.dataset.ui === 'profile-edit'`, 3000);
    check(s, 'a page of other blocks waits for the editor, and is drawn once it is closed, focus on Edit profile', !tooSoon && anew && !(await js(`!!${ui('profile-editor')}`)) && (await js(`document.activeElement?.dataset.ui`)) === 'profile-edit', { under: tooSoon, anew, focus: await focused() });
    await pushPage(`/people/${readerId}`, null);
    await drawnAnew(4000);
    await api('PATCH', `/profiles/${readerId}`, { about: 'Reads the check.' }, reader.token);
    await js(`document.dispatchEvent(new Event('visibilitychange'))`);
    await until(`${q('[data-ui="profile-header"] .page-head-about')}?.textContent === 'Reads the check.'`, 6000);
    await clickOn('[data-ui="profile-edit"]');
    await until(ui('profile-avatar-pick'), 8000);
    const bytes = png(64, 64, [40, 120, 200]).toString('base64');
    await js(`(() => { const b = atob('${bytes}'); const a = new Uint8Array(b.length); for (let i = 0; i < b.length; i++) a[i] = b.charCodeAt(i);
        const dt = new DataTransfer(); dt.items.add(new File([a], 'face.png', { type: 'image/png' }));
        const input = ${q('[data-ui="profile-avatar-file"]')}; input.files = dt.files; input.dispatchEvent(new Event('change')); })()`);
    await until(`${q('[data-ui="profile-avatar"] img')} && !${ui('profile-avatar-progress')}`, 10000);
    const withPicture = (await api('GET', `/profiles/${readerId}`, undefined, reader.token)).avatar;
    check(s, 'a picture chosen is uploaded and made the profile’s at once, and shown', !!withPicture && (await textOf('[data-ui="profile-edit-cancel"]')) === words['web.profile.edit.done'], { avatar: withPicture, button: await textOf('[data-ui="profile-edit-cancel"]') });
    // What is written and not saved yet would go with a press on it: it is Cancel again, and Done once that is undone.
    const button = () => textOf('[data-ui="profile-edit-cancel"]');
    await js(`${q('[data-ui="profile-editor"] [name="about"]')}.focus(); ${q('[data-ui="profile-editor"] [name="about"]')}.select()`);
    await typeText('Not saved');
    await until(`${ui('profile-edit-cancel')}.textContent.trim() === ${JSON.stringify(words['web.cancel'])}`, 1500);
    const whileTyped = await button();
    await js(`${q('[data-ui="profile-editor"] [name="about"]')}.select()`);
    await typeText('Reads the check.');
    await until(`${ui('profile-edit-cancel')}.textContent.trim() === ${JSON.stringify(words['web.profile.edit.done'])}`, 1500);
    check(s, 'after a picture, the button says Cancel while something typed is not saved, and Done when nothing is', whileTyped === words['web.cancel'] && (await button()) === words['web.profile.edit.done'], { whileTyped, then: await button() });
    await clickOn('[data-ui="profile-avatar-remove"]');
    await until(`!${q('[data-ui="profile-avatar"] img')}`, 8000);
    await sleep(200);
    check(s, 'and Remove takes it off, focus on the button that chooses one', (await api('GET', `/profiles/${readerId}`, undefined, reader.token)).avatar === null && (await js(`document.activeElement?.dataset.ui`)) === 'profile-avatar-pick', await focused());
    await clickOn('[data-ui="profile-edit-cancel"]');
    // Done asks for the page again, and focus is back on the button once that has come: an editor opened before would go with the page it was on.
    await until(`!${ui('profile-editor')} && document.activeElement?.dataset.ui === 'profile-edit'`, 8000);

    // The site's own fields, one of each type at stake, made by the owner and removed again.
    await confirmed(admin);
    const made = [];
    const field = async (name, type, more = {}) => made.push(await api('POST', '/admin/fields', { form: 'person', name: `e2e_${name}`, type, displays: ['edit', 'info'], labels: { en: `E2E ${name}` }, ...more }, admin.token));
    for (const [name, type] of [['number', 'number'], ['range', 'range'], ['day', 'date'], ['moment', 'datetime'], ['story', 'rich_text'], ['yes', 'boolean'], ['lines', 'textarea']]) await field(name, type);
    await field('pick', 'radio', { list: 'Sex' });
    // The server's copy of the definitions follows a moment after.
    for (let i = 0; i < 50 && (await api('GET', `/forms/identity.profile?id=${readerId}`, undefined, reader.token)).fields.filter((f) => f.field.startsWith('fields.e2e_')).length < made.length; i++) await sleep(100);
    const story = '<p>One <strong>two</strong> <a href="https://example.com/">three</a></p><ul><li>four</li></ul>';
    const given = { number: { type: 'number', value: 7 }, range: { type: 'range', min: 18, max: 32 }, day: { type: 'date', value: '1990-05-04' }, moment: { type: 'datetime', value: '2026-12-15T18:00:00Z' }, story: { type: 'rich_text', value_html: story }, yes: { type: 'boolean', value: false }, lines: { type: 'textarea', value: 'One line,\nand another' }, pick: { type: 'radio', value: '1' } };
    await api('PATCH', `/profiles/${readerId}`, { fields: Object.entries(given).map(([name, value]) => ({ field: `e2e_${name}`, value })) }, reader.token);
    const stored = async () => Object.fromEntries((await api('GET', `/profiles/${readerId}/info`, undefined, reader.token)).fields.filter((f) => f.name.startsWith('e2e_')).map((f) => [f.name.slice(4), f.value]));
    const before = await stored();
    await go(`/people/${readerId}/about`);
    await until(`document.querySelector('.block-profile_info dt') && [...document.querySelectorAll('.block-profile_info dt')].some((d) => d.textContent === 'E2E pick')`, 8000);
    const info = await js(`(() => { const out = {}; for (const dt of document.querySelectorAll('.block-profile_info dt')) if (dt.textContent.startsWith('E2E ')) { const dd = dt.nextElementSibling; out[dt.textContent.slice(4)] = { text: dd.textContent, html: dd.innerHTML, lines: getComputedStyle(dd).whiteSpaceCollapse, at: dd.querySelector('time')?.getAttribute('datetime') ?? null }; } return out; })()`);
    const inHere = await js(`new Intl.DateTimeFormat('en', { dateStyle: 'long', timeStyle: 'short' }).format(new Date('2026-12-15T18:00:00Z'))`);
    check(s, 'Info shows every type: a yes or no in words, both ends of a range, formatted text with its marks, a date and a time as this reader writes them, a text’s own lines', info.yes?.text === words['web.profile.info.no'] && info.range?.text === '18 – 32' && !!info.story?.html.includes('<strong>two</strong>') && info.story.html.includes('<li>four</li>') && info.day?.text === 'May 4, 1990' && info.day.at === '1990-05-04' && info.moment?.text === inHere && !!info.lines?.lines.startsWith('preserve'), info);
    const openEditor = async () => {
        if (!(await js(`!!${ui('profile-editor')}`))) await clickOn('[data-ui="profile-edit"]');
        await until(`${q('[data-field="fields.e2e_number"] input')}`, 8000);
        await sleep(200);
    };
    const of = (name) => `[data-ui="profile-field"][data-field="fields.e2e_${name}"]`;
    /** Into the control: what is there selected, then typed over; `text` null empties it a key at a time, as a date's part is. */
    const put = async (selector, text) => {
        await js(`(() => { const i = ${q(selector)}; i?.focus(); if (i && i.type !== 'datetime-local') i.select(); })()`);
        if (text === null) await key('Backspace');
        else await typeText(text);
    };
    const errors = () => js(`Object.fromEntries([...document.querySelectorAll('[data-ui="profile-editor"] [data-ui="profile-field"]')].flatMap((f) => { const e = [...f.querySelectorAll('[data-ui="field-error"]')].find((x) => x.offsetParent); return e ? [[f.dataset.field.replace('fields.e2e_', ''), e.textContent.trim()]] : []; }))`);
    await openEditor();
    await put(`${of('number')} input`, '1e');
    await put(`${of('range')} [name="fields.e2e_range.max"]`, null);
    await put(`${of('day')} .ui-date-field`, '13/45/2020');
    await put(`${of('moment')} input`, null);
    mark = sent.length;
    await clickOn('[data-ui="profile-edit-save"]');
    await sleep(500);
    const held = { errors: await errors(), open: await js(`!!${ui('profile-editor')}`), sent: sent.slice(mark).filter((r) => r.method === 'PATCH').length, focus: await js(`document.activeElement?.getAttribute('name')`), typed: await js(`${q(`${of('day')} .ui-date-field`)}?.value ?? null`), stored: await stored() };
    check(s, 'a number, a date or a date and time that can’t be read, and half a range, are said at their fields: nothing sent, nothing erased, the form still open, focus on the first', held.open && held.sent === 0 && held.focus === 'fields.e2e_number' && held.typed === '13/45/2020' && held.errors.number === words['problem.invalid'] && held.errors.day === words['problem.invalid'] && held.errors.moment === words['problem.invalid'] && held.errors.range === words['web.problem.half_range'] && Object.keys(held.errors).length === 4 && JSON.stringify(held.stored) === JSON.stringify(before), held);
    // Put right, they go; formatted text is written on in the app's editor; the choice is taken back.
    await openEditor();
    await put(`${of('number')} input`, '8');
    await put(`${of('range')} [name="fields.e2e_range.max"]`, '40');
    await put(`${of('day')} .ui-date-field`, '6/7/1991');
    await key('Tab');
    await js(`(() => { const i = ${q(`${of('moment')} input`)}; if (i) { i.value = '2026-12-16T09:30'; i.dispatchEvent(new Event('input', { bubbles: true })); } })()`);
    await js(`(() => { const box = ${q(`${of('story')} :is([contenteditable], textarea)`)}; if (!box) return; box.focus(); if (box.value !== undefined) return box.setSelectionRange(3, 3); const r = document.createRange(); r.setStart(box.querySelector('p').firstChild, 3); r.collapse(true); const g = getSelection(); g.removeAllRanges(); g.addRange(r); })()`);
    await typeText(' and');
    const empty = await js(`(() => { const r = ${q(`${of('pick')} input[value=""]`)}; r?.click(); return r?.closest('label').textContent.trim() ?? null; })()`);
    mark = sent.length;
    await clickOn('[data-ui="profile-edit-save"]');
    await until(`!${ui('profile-editor')} && document.activeElement?.dataset.ui === 'profile-edit'`, 8000);
    const now = await stored();
    check(s, 'put right, they are saved; formatted text written on keeps its link, bold and list; an optional choice is taken back with Not chosen', now.number?.value === 8 && now.range?.max === 40 && now.day?.value === '1991-06-07' && now.moment?.value !== before.moment.value && !!now.story?.value_html.includes('One and') && now.story.value_html.includes('<strong>two</strong>') && now.story.value_html.includes('href="https://example.com/"') && now.story.value_html.includes('<li>four</li>') && empty === words['web.profile.edit.none'] && !now.pick, { empty, now, errors: await errors() });
    // Opened and saved as it is, nothing is sent: the editor's own writing of the text isn't a change.
    await openEditor();
    mark = sent.length;
    await clickOn('[data-ui="profile-edit-save"]');
    await until(`!${ui('profile-editor')}`, 8000);
    check(s, 'a form saved as it came sends nothing, formatted text among it', sent.slice(mark).filter((r) => r.method === 'PATCH').length === 0, sent.slice(mark).filter((r) => r.method === 'PATCH').map((r) => r.url));
    for (const f of made) await api('DELETE', `/admin/fields/${f.id}`, undefined, admin.token);
    await go(`/people/${readerId}`);
    await until(ui('profile-edit'), 8000);

    // A cover, over the header's line: it scrolls away before the header stays at the top and turns compact.
    await clickOn('[data-ui="profile-edit"]');
    await until(ui('profile-cover-pick'), 8000);
    // Placed in its frame first (web/src/compose/crop-dialog.tsx): a tall picture, red over blue.
    const tall = png(900, 1200, [200, 30, 30], [30, 30, 200]).toString('base64');
    const chooseCover = async (base64 = tall, type = 'image/png') => {
        await js(`(() => { const b = atob('${base64}'); const a = new Uint8Array(b.length); for (let i = 0; i < b.length; i++) a[i] = b.charCodeAt(i);
            const dt = new DataTransfer(); dt.items.add(new File([a], 'cover.png', { type: '${type}' }));
            const input = ${q('[data-ui="profile-cover-file"]')}; input.files = dt.files; input.dispatchEvent(new Event('change')); })()`);
        await until(ui('cover-crop-stage'), 8000);
        await sleep(400);
    };
    /** The frame, the picture in it, in pixels of the page, and what the dialog says and holds. */
    const crop = () => js(`(() => { const s = ${ui('cover-crop-stage')}, d = s?.closest('.ui-dialog'); if (!s) return null;
        const box = (e) => { const r = e.getBoundingClientRect(); return { x: r.x, y: r.y, w: r.width, h: r.height }; };
        return { stage: box(s), picture: box(s.querySelector('img')), dialog: box(d), wide: d.scrollWidth > d.clientWidth, tall: d.scrollHeight > d.clientHeight, percent: ${ui('cover-crop-percent')}.textContent.trim(), focus: document.activeElement?.dataset.ui }; })()`);
    const near = (a, b, by = 1.5) => Math.abs(a - b) <= by;
    const filled = (c) => c.picture.x <= c.stage.x + 1 && c.picture.y <= c.stage.y + 1 && c.picture.x + c.picture.w >= c.stage.x + c.stage.w - 1 && c.picture.y + c.picture.h >= c.stage.y + c.stage.h - 1;
    /** Not stretched: the picture is drawn in its own shape. */
    const unstretched = (c) => near(c.picture.w / c.picture.h, 0.75, 0.01);
    const mouse = (type, x, y, more = {}) => send('Input.dispatchMouseEvent', { type, x, y, ...more });
    const writes = (from) => sent.slice(from).filter((r) => r.method !== 'GET' && /\/uploads|\/cover/.test(r.url));
    const coverNow = async () => (await api('GET', `/profiles/${readerId}`, undefined, reader.token)).cover;

    let from = sent.length;
    await chooseCover();
    const first = await crop();
    const middle = [first.stage.x + first.stage.w / 2, first.stage.y + first.stage.h / 2];
    check(s, 'a cover chosen opens in a 16:9 frame, in the middle of the window, the frame filled and focused, before anything is sent', near(first.stage.w / first.stage.h, 16 / 9, 0.02) && near(first.dialog.x + first.dialog.w / 2, (await js('innerWidth')) / 2, 10) && near(first.dialog.y + first.dialog.h / 2, (await js('innerHeight')) / 2, 2) && filled(first) && unstretched(first) && !first.wide && !first.tall && first.percent === '100%' && first.focus === 'cover-crop-stage' && writes(from).length === 0, first);
    // The mouse: a drag follows the hand and stops at the picture's edge; the wheel zooms at the pointer.
    await mouse('mousePressed', ...middle, { button: 'left', buttons: 1, clickCount: 1 });
    await mouse('mouseMoved', middle[0] + 30, middle[1] + 40, { button: 'left', buttons: 1 });
    await mouse('mouseMoved', middle[0] + 30, middle[1] + 60, { button: 'left', buttons: 1 });
    await mouse('mouseReleased', middle[0] + 30, middle[1] + 60, { button: 'left', clickCount: 1 });
    await sleep(100);
    const dragged = await crop();
    await mouse('mouseWheel', first.stage.x + 40, first.stage.y + 40, { deltaX: 0, deltaY: -200 });
    await sleep(100);
    const wheeled = await crop();
    const beneath = (c) => [(first.stage.x + 40 - c.picture.x) / c.picture.w, (first.stage.y + 40 - c.picture.y) / c.picture.h];
    check(s, 'dragged, the picture follows the pointer; the wheel zooms, what is under the pointer staying there, and it is never stretched', near(dragged.picture.y - first.picture.y, 60) && near(dragged.picture.x, first.picture.x) && wheeled.picture.w > dragged.picture.w * 1.2 && beneath(wheeled).every((v, i) => near(v, beneath(dragged)[i], 0.01)) && [dragged, wheeled].every((c) => filled(c) && unstretched(c)), { first, dragged, wheeled });
    // Let go where the page isn't told, as in a menu opened meanwhile: the picture isn't stuck to the pointer.
    await mouse('mousePressed', ...middle, { button: 'left', buttons: 1, clickCount: 1 });
    await mouse('mouseMoved', middle[0] + 60, middle[1] + 60);
    await mouse('mouseMoved', middle[0] + 90, middle[1] + 90);
    await sleep(100);
    const letGo = await crop();
    await mouse('mouseReleased', middle[0] + 90, middle[1] + 90, { button: 'left', clickCount: 1 });
    check(s, 'a drag whose end the page was not told of is over: the picture does not follow the bare pointer', near(letGo.picture.x, wheeled.picture.x) && near(letGo.picture.y, wheeled.picture.y), { wheeled: wheeled.picture, letGo: letGo.picture });
    // Two fingers spread to twice as far apart zoom to twice as large; one finger's press brings what it pressed to the middle.
    await clickOn('[data-ui="cover-crop-cancel"]');
    await until(`!${ui('cover-crop-stage')}`, 4000);
    const canceled = { sent: writes(from).length, cover: await coverNow(), focus: await js(`document.activeElement?.dataset.ui`) };
    await chooseCover();
    const touch = (type, points) => send('Input.dispatchTouchEvent', { type, touchPoints: points.map(([x, y], id) => ({ x, y, id })) });
    const apart = (by) => [[middle[0] - by, middle[1]], [middle[0] + by, middle[1]]];
    await touch('touchStart', [apart(40)[0]]);
    await touch('touchStart', apart(40));
    for (const by of [50, 60, 70, 80]) await touch('touchMove', apart(by));
    await touch('touchEnd', []);
    await sleep(100);
    const pinched = await crop();
    await touch('touchStart', [[middle[0], first.stage.y + first.stage.h * 0.8]]);
    await touch('touchEnd', []);
    await sleep(100);
    const tapped = await crop();
    check(s, 'two fingers zoom it and a press brings a part to the middle', near(parseInt(pinched.percent, 10), 200, 6) && near(tapped.picture.y - pinched.picture.y, -0.3 * first.stage.h, 3) && [pinched, tapped].every((c) => filled(c) && unstretched(c)), { pinched, tapped });
    await key('Escape');
    await until(`!${ui('cover-crop-stage')}`, 4000);
    check(s, 'given up, with Cancel or Escape, nothing is sent and focus is back on the button that chooses one', canceled.sent === 0 && !canceled.cover && canceled.focus === 'profile-cover-pick' && writes(from).length === 0 && !(await coverNow()) && (await js(`document.activeElement?.dataset.ui`)) === 'profile-cover-pick', canceled);
    // An SVG isn't drawn into a picture: it goes as it is, and is refused at the field.
    await js(`(() => { const dt = new DataTransfer(); dt.items.add(new File(['<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 9"><rect width="16" height="9"/></svg>'], 'cover.svg', { type: 'image/svg+xml' }));
        const input = ${q('[data-ui="profile-cover-file"]')}; input.files = dt.files; input.dispatchEvent(new Event('change')); })()`);
    const noSvg = await until(`${ui('profile-editor')}.querySelector('[role="alert"]')?.textContent.trim()`, 8000);
    check(s, 'an SVG is refused in words, with no frame to place it in', !!noSvg && !(await js(`!!${ui('cover-crop-stage')}`)) && !(await coverNow()), noSvg);
    // By keyboard alone: zoomed in and out, moved to its lower end, and applied.
    await chooseCover();
    await key('+');
    await key('+');
    await sleep(100);
    const closer = await crop();
    await key('-');
    await key('-');
    for (let i = 0; i < 45; i++) await key('ArrowUp');
    await sleep(100);
    const lower = await crop();
    const told = await textOf('[data-ui="cover-crop-at"]');
    from = sent.length;
    await clickOn('[data-ui="cover-crop-apply"]');
    await until(`${q('[data-ui="profile-header"] > .page-cover img')} && !${ui('profile-cover-progress')} && !${ui('cover-crop-stage')}`, 10000);
    // What was sent, as the site serves it: the lower part, all blue, 16:9 and no larger than it was.
    const kept = await js(`(async () => { const i = new Image(); i.src = ${JSON.stringify(await coverNow())}; await i.decode(); const c = document.createElement('canvas'); c.width = i.naturalWidth; c.height = i.naturalHeight; const x = c.getContext('2d'); x.drawImage(i, 0, 0);
        const at = (y) => [...x.getImageData(i.naturalWidth / 2, y, 1, 1).data].slice(0, 3); return { size: [i.naturalWidth, i.naturalHeight], top: at(5), bottom: at(i.naturalHeight - 5) }; })()`);
    const blue = ([r, , b]) => b > 150 && r < 80;
    check(s, 'by keyboard it is zoomed and moved, a screen reader told where to, and what Apply keeps is what the frame showed: 16:9, its lower part, no larger than it was', closer.percent === '150%' && lower.percent === '100%' && near(lower.picture.y + lower.picture.h, lower.stage.y + lower.stage.h) && told === fill('web.cover_crop.at', { across: 50, down: 100 }) && kept.size[0] === 900 && kept.size[1] === 506 && blue(kept.top) && blue(kept.bottom) && writes(from).length === 2, { closer: closer.percent, lower, told, kept, sent: writes(from).map((r) => [r.method, r.url]) });
    await clickOn('[data-ui="profile-edit-cancel"]');
    await until(`!${ui('profile-editor')} && ${ui('profile-edit')}`, 8000);
    await go(`/people/${readerId}`);
    await until(`${ui('profile-edit')} && ${q('[data-ui="profile-header"] > .page-cover img')}?.complete`, 8000);
    // Changed on itself too, by whose it is.
    const older = await coverNow();
    await js(`(() => { const b = atob('${tall}'); const a = new Uint8Array(b.length); for (let i = 0; i < b.length; i++) a[i] = b.charCodeAt(i);
        const dt = new DataTransfer(); dt.items.add(new File([a], 'cover.png', { type: 'image/png' }));
        const input = ${q('[data-ui="cover-change-file"]')}; input.files = dt.files; input.dispatchEvent(new Event('change')); })()`);
    await until(ui('cover-crop-stage'), 8000);
    await sleep(400);
    await clickOn('[data-ui="cover-crop-apply"]');
    const swapped = await until(`!${ui('cover-crop-stage')} && ${ui('cover-change')}?.getAttribute('aria-disabled') !== 'true' && !${q('[data-ui="profile-header"] > .page-cover img')}?.src.includes(${JSON.stringify(older)})`, 12000);
    const newer = await coverNow();
    check(s, 'the owner changes the cover on the cover itself, and it is there at once', swapped && newer !== older && (await js(`${q('[data-ui="profile-header"] > .page-cover img')}.src.includes(${JSON.stringify(newer)})`)), { older, newer });
    await until(`document.activeElement?.dataset.ui === 'cover-change'`, 3000);
    check(s, 'and focus is back on its button, the page drawn as it is now', (await js(`document.activeElement?.dataset.ui`)) === 'cover-change', await focused());
    await sleep(400);
    await js(`${q('.layout-main')}.style.minHeight = '3000px'`);
    await sleep(400);
    const placed = () => js(`(() => { const h = ${ui('profile-header')}; return { y: scrollY, row: Math.round(h.querySelector('.page-head-row').getBoundingClientRect().top), under: Math.round(${q('.layout-main')}.getBoundingClientRect().top + scrollY), compact: h.hasAttribute('data-compact') }; })()`);
    const covered = await placed();
    await js(`scrollTo(0, 100)`);
    await sleep(400);
    const partly = await placed();
    await js(`scrollTo(0, 400)`);
    await until(`${ui('profile-header')}.hasAttribute('data-compact')`, 3000);
    await sleep(400);
    const away = await placed();
    check(s, 'a cover scrolls away with the page first, then the header stays, compact, and what is under it never moves', !covered.compact && !partly.compact && partly.row === covered.row - 100 && away.compact && away.row >= 0 && away.row < 20 && [partly, away].every((p) => Math.abs(p.under - covered.under) <= 1), { covered, partly, away });
    // Back to it left partway past its cover, or well under it: the header is as it was, and knows its cover's height.
    const leaveAt = async (y, there = 0) => {
        await go(`/people/${readerId}`);
        await until(`${ui('profile-edit')} && ${q('[data-ui="profile-header"] > .page-cover img')}?.complete`, 8000);
        await js(`${q('.layout-main')}.style.minHeight = '3000px'`);
        await sleep(300);
        await js(`scrollTo(0, ${y})`);
        await sleep(400);
        await js(`${q('.sidebar a[href="/people"], nav a[href="/people"]')}.click()`);
        await until(ui('people-list'), 8000);
        await js(`(() => { const s = new CSSStyleSheet(); s.replaceSync('.layout-main { min-height: 3000px }'); document.adoptedStyleSheets = [s]; })(); scrollTo(0, ${there})`);
        if (there) await until(`${q('.page-head[data-compact]')}`, 3000);
        await sleep(300);
        await js(`history.back()`);
        await until(ui('profile-edit'), 8000);
        await sleep(700);
        return js(`(() => { const h = ${ui('profile-header')}; return { y: scrollY, compact: h.hasAttribute('data-compact'), cover: !!h.querySelector('.page-cover')?.offsetHeight }; })()`);
    };
    const partway = await leaveAt(100);
    const fromCompact = await leaveAt(100, 600);
    const under = await leaveAt(600);
    // Up to just over where the cover ends, by the reader's own wheel.
    await send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: 640, y: 500, deltaX: 0, deltaY: -450 });
    await until(`!${ui('profile-header')}.hasAttribute('data-compact')`, 3000);
    const grown = await js(`({ y: scrollY, compact: ${ui('profile-header')}.hasAttribute('data-compact') })`);
    check(s, 'Back to a page left partway past its cover leaves the header full, whatever the other page’s was; left further down, it grows as the cover comes back, not only at the very top', [partway, fromCompact].every((p) => !p.compact && p.cover && Math.abs(p.y - 100) <= 1) && under.compact && !grown.compact && grown.y > 0, { partway, fromCompact, under, grown });
    // Back between two tabs of the page draws no page: the header goes on answering the scroll at once.
    await js(`scrollTo(0, 0)`);
    // Full again first: pressed while the header grows, the tab would move from under the pointer.
    await until(`scrollY === 0 && !${ui('profile-header')}.hasAttribute('data-compact')`, 3000);
    await sleep(400);
    await clickOn('[data-ui="profile-sections"] a[data-section="about"]');
    const wentAbout = await until(`location.pathname.endsWith('/about')`, 6000);
    await sleep(500);
    if (wentAbout) await js(`history.back()`);
    await until(`location.pathname === '/people/${readerId}'`, 6000);
    await sleep(400);
    await js(`scrollTo(0, 900)`);
    const answered = await until(`${ui('profile-header')}.hasAttribute('data-compact')`, 800);
    check(s, 'after Back between a profile’s tabs, the header turns compact as the page is scrolled, not seconds later', wentAbout && answered, { wentAbout, ...(await placed()) });
    await api('DELETE', `/profiles/${readerId}/cover`, undefined, reader.token);
    await js(`scrollTo(0, 0)`);

    // The editor gives way to another of the page's tabs.
    await go(`/people/${readerId}`);
    await until(ui('profile-edit'), 8000);
    await clickOn('[data-ui="profile-edit"]');
    await until(ui('profile-editor'), 8000);
    await clickOn('[data-ui="profile-sections"] a[data-section="followers"]');
    const gaveWay = await until(`!${ui('profile-editor')} && ${q('.page-section')}?.offsetParent && location.pathname.endsWith('/followers')`, 6000);
    check(s, 'a tab pressed while the profile is edited shows what it leads to', gaveWay, await js('location.pathname'));

    // An added tab's own address, opened as a link: the page's other tabs lead from the profile, and removing it lands there.
    const ownTab = await api('POST', `/profiles/${readerId}/tabs`, { name: 'Notes', kind: 'posts.list' }, reader.token);
    await go(`/people/${readerId}/tabs/${ownTab.id}`);
    await until(`${q(`[data-ui="profile-sections"] a[data-section="${ownTab.id}"][aria-current]`)}`, 8000);
    const hrefs = await js(`Object.fromEntries([...document.querySelectorAll('[data-ui="profile-sections"] a')].map((a) => [a.dataset.section, a.getAttribute('href')]))`);
    check(s, 'an added tab opened by its address: the other tabs lead to the profile and its sections', hrefs.timeline === `/people/${readerId}` && hrefs.about === `/people/${readerId}/about` && hrefs[ownTab.id] === `/people/${readerId}/tabs/${ownTab.id}`, hrefs);
    /** Its menu, by a right-click on it. */
    const ownTabMenu = async (value) => {
        await until(`${q(`[data-ui="profile-sections"] a[data-section="${ownTab.id}"]`)}?.hasAttribute('data-menu')`, 8000);
        const at = await js(`(() => { const b = ${q(`[data-ui="profile-sections"] a[data-section="${ownTab.id}"]`)}.getBoundingClientRect(); return { x: b.left + b.width / 2, y: b.top + b.height / 2 }; })()`);
        for (const type of ['mousePressed', 'mouseReleased']) await send('Input.dispatchMouseEvent', { type, ...at, button: 'right', clickCount: 1 });
        await until(q(`[data-ui="context-menu"] [data-value="${value}"]`), 6000);
        await clickOn(`[data-ui="context-menu"] [data-value="${value}"]`);
    };
    // Saved, but the page can't be read again just then: it is saved all the same, and says so.
    await ownTabMenu('edit');
    await until(ui('profile-tab-name'), 6000);
    await sleep(200);
    await js(`${ui('profile-tab-name')}.select()`);
    await typeText('Papers');
    await send('Network.setBlockedURLs', { urls: ['*/api/v1/layout/resolve*'] });
    await clickOn('[data-ui="profile-tab-save"]');
    const saidSo = await until(`!${ui('profile-tab-dialog')} && document.body.textContent.includes(${JSON.stringify(words['web.lists.tab.updated'])})`, 6000);
    await send('Network.setBlockedURLs', { urls: [] });
    const nowNamed = (await api('GET', `/layout/resolve?platform=web&path=${encodeURIComponent(`/people/${readerId}`)}`, undefined, reader.token)).profile_tabs;
    check(s, 'a tab saved while the page can’t be read again is saved, and says so, not that it failed', saidSo && JSON.stringify(nowNamed).includes('"Papers"'), { saidSo, nowNamed });
    await ownTabMenu('remove');
    await until(ui('profile-tab-remove'), 6000);
    await clickOn('[data-ui="profile-tab-remove"]');
    const landedOn = await until(`location.pathname === '/people/${readerId}' && !${ui('profile-tab-gone')}?.offsetParent`, 6000);
    check(s, 'and removing it there lands on the profile', landedOn, await js('location.pathname'));

    // ---------- People ----------
    mark = sent.length;
    await go('/people');
    await until(`${q('.member-main [data-ui="person"]')}`, 8000);
    const PERSON = '.member-main [data-ui="person"]';
    const rows = await count(PERSON);
    check(s, 'People: the layout’s list with no request of its own, and a search in the page’s header', rows > 0 && (await js(`!!${q('.page-head [data-ui="page-header-search"]')}`)) && asked(/\/api\/v1\/people/, mark).length === 0, rows);
    // The next page comes as the list's end nears.
    if (rows >= 20) {
        await js(`${q('.member-main [data-ui="list-more"]')}?.scrollIntoView()`);
        await until(`document.querySelectorAll('${PERSON}').length > ${rows}`, 6000);
        check(s, 'the next page of people comes on scrolling to the end', (await count(PERSON)) > rows, { rows, more: await count(PERSON) });
        await js(`scrollTo(0, 0)`);
    }
    mark = sent.length;
    await clickOn('[data-ui="page-header-search"]');
    await until(`document.activeElement === ${ui('list-search-field')}`, 4000);
    await typeText(author.name);
    await until(`location.search.startsWith('?q=') && document.querySelectorAll('${PERSON}').length < ${rows}`, 6000);
    await sleep(300);
    const found = await js(`[...document.querySelectorAll('${PERSON}')].map((p) => p.dataset.id)`);
    const said = await textOf('[data-ui="list-search-status"]');
    check(s, 'a search shows who it found in the list’s place, said politely; the field keeps focus', found.includes(authorId) && said === fill('web.lists.search.found', { count: found.length }) && (await js(`document.activeElement === ${ui('list-search-field')}`)), { found: found.length, said });
    await clickOn('[data-ui="list-search-clear"]');
    await until(`location.search === '' && document.querySelectorAll('${PERSON}').length >= ${rows}`, 6000);
    check(s, 'emptied, the list is back', (await count(PERSON)) >= rows, await count(PERSON));

    // ---------- Row actions (docs/web-frame.md): the `profile_row` menu, Follow ----------
    const rowFollow = (id) => `.member-main [data-ui="person"][data-id="${id}"] [data-ui="row-action"][data-action="graph.follow"]`;
    const authorRow = await js(`(() => { const b = ${q(rowFollow(authorId))}; return b && [b.getAttribute('aria-pressed'), b.textContent.trim(), b.getAttribute('aria-label')]; })()`);
    const ownRow = await js(`!!${q(`.member-main [data-ui="person"][data-id="${readerId}"] [data-ui="row-actions"]`)}`);
    check(s, 'People’s rows offer Follow as the row menu has it: pressed and worded Following on one they follow, named for the row; nothing on their own', authorRow?.[0] === 'true' && authorRow[1] === words['row_action.graph.follow.following'] && authorRow[2] === fill('row_action.graph.follow.following.named', { name: author.name }) && !ownRow, { authorRow, ownRow });
    const stranger = await js(`(() => { const b = [...document.querySelectorAll('.member-main [data-ui="row-action"][data-action="graph.follow"][data-state="follow"]')][0]; return b ? b.closest('[data-ui="person"]').dataset.id : null; })()`);
    const followsStranger = async () => (await api('GET', `/profiles/${stranger}/connections`, undefined, reader.token)).viewer?.following;
    if (stranger) {
        await clickOn(rowFollow(stranger));
        await until(`${q(rowFollow(stranger))}?.getAttribute('aria-pressed') === 'true'`, 4000);
        await sleep(400);
        check(s, 'a row’s Follow follows at once: pressed, worded Following, focus kept, and una-rs agrees', (await textOf(rowFollow(stranger))) === words['row_action.graph.follow.following'] && (await js(`document.activeElement === ${q(rowFollow(stranger))}`)) && (await followsStranger()) === true, { focus: await focused(), api: await followsStranger() });
        await key('Enter');
        await until(`${q(rowFollow(stranger))}?.getAttribute('aria-pressed') === 'false'`, 4000);
        await sleep(400);
        check(s, 'and by keyboard, unfollows: Follow again, focus kept', (await textOf(rowFollow(stranger))) === words['row_action.graph.follow.follow'] && (await js(`document.activeElement === ${q(rowFollow(stranger))}`)) && (await followsStranger()) === false, await followsStranger());
    } else check(s, 'a row’s Follow follows at once: pressed, worded Following, focus kept, and una-rs agrees', false, 'no one to follow on People');
    // A profile's connections: whom the reader follows, each row with Following.
    await go(`/profiles/${readerId}?section=following`);
    await until(`${q('[data-ui="profile-list"][data-list="following"] [data-ui="person"]')}`, 8000);
    const followingRow = await js(`${q(`[data-ui="profile-list"] [data-ui="person"][data-id="${authorId}"] [data-ui="row-action"][data-action="graph.follow"]`)}?.getAttribute('aria-pressed') ?? null`);
    check(s, 'a profile’s Following lists rows with the same actions: the author, Following', followingRow === 'true', followingRow);

    // ---------- Phone width ----------
    await viewport(390, 800);
    for (const path of [`/people/${authorId}`, `/people/${authorId}/followers`, '/people']) {
        await go(path);
        await until(`${ui('profile-header')} || ${ui('people-list')}`, 8000);
        await sleep(300);
    }
    const sideways = {};
    for (const path of [`/people/${authorId}/about`, `/people/${readerId}`]) {
        await go(path);
        await until(ui('profile-header'), 8000);
        await sleep(300);
        sideways[path.replace(/\d{6,}/, '…')] = await js(`document.documentElement.scrollWidth - document.documentElement.clientWidth`);
    }
    check(s, 'at 390 px a profile and its sections don’t scroll sideways', Object.values(sideways).every((w) => w <= 0), sideways);
    // All there is to do with somebody (a friend request to answer), also at 320 px, where it takes two lines.
    await api('POST', `/profiles/${readerId}/friend`, {}, author.token);
    const wide = {};
    for (const width of [390, 320]) {
        await viewport(width, 800);
        await go(`/people/${authorId}`);
        await until(`${ui('profile-friend')}?.dataset.standing === 'received'`, 8000);
        await sleep(300);
        wide[width] = await js(`(() => { const edge = document.documentElement.clientWidth; return { over: document.documentElement.scrollWidth - edge, out: [...document.querySelectorAll('[data-ui="profile-actions"] .button')].filter((b) => b.getBoundingClientRect().right > edge + 0.5).length }; })()`);
    }
    check(s, 'with a friend request to answer every action is on the screen, at 390 px and at 320 px', Object.values(wide).every((w) => w.over <= 0 && w.out === 0), wide);
    // Compact on a phone: what the line has no room for is in the menu, and answering the request keeps focus.
    await js(`${q('.layout-main')}.style.minHeight = '3000px'; scrollTo(0, 600)`);
    await until(`${ui('profile-header')}.hasAttribute('data-compact')`, 3000);
    await sleep(300);
    const inMenu = await entries();
    await clickOn('[data-ui="profile-friend"]');
    await until(`${ui('profile-friend')}?.dataset.standing === 'friends'`, 6000);
    await idle();
    await sleep(100);
    check(s, 'compact on a phone, the menu offers Decline and Message too; Accept there leaves focus on the menu', inMenu.includes('decline') && inMenu.some((v) => v?.startsWith('/messages/new?to=')) && (await js(`document.activeElement?.dataset.ui`)) === 'menu-trigger' && (await relation()).friends, { inMenu, focus: await focused() });
    await api('DELETE', `/profiles/${readerId}/friend`, undefined, author.token);
    await viewport(390, 800);
    await shot('profile-own-390');
    await viewport(1280, 800);

    // ---------- A guest ----------
    await clearSession();
    await go(`/people/${authorId}`);
    await until(`document.querySelector('.page-head[data-subject="profile"] h1')`, 6000);
    check(s, 'a guest gets the guests’ header: nothing to press', !(await js(`!!${ui('profile-actions')}`)) && !(await js(`!!${ui('profile-sections')}`)), await textOf('main h1'));
    // A section's address, old style, for a guest: its path, and the profile's page rendered there, not "not found".
    await go(`/profiles/${authorId}?section=followers`);
    await until(`document.querySelector('.page-head[data-subject="profile"] h1')`, 6000);
    check(s, 'a guest on a section’s old address lands on its path with the profile’s page, not “not found”', (await js('location.pathname + location.search')) === `/people/${authorId}/followers` && (await textOf('.page-head[data-subject="profile"] h1')) === author.name && !(await js(`!!${ui('not-found')}`)), { at: await js('location.pathname + location.search'), h1: await textOf('.block-profile h1') });

    // An event for a guest: a link to one of its comments shows it, and its tabs are pressed without the page going blank.
    const meetup = await api('POST', '/events', { title: 'A meetup for guests', body_html: '<p>Come along.</p>'.repeat(30), starts_at: '2027-03-01T18:00:00Z', timezone: 'UTC' }, author.token);
    let last;
    for (let i = 0; i < 15; i++) last = await api('POST', `/content/${meetup.id}/comments`, { body: `Comment ${i} of the check` }, author.token);
    await go(`/events/${meetup.id}#comment-${last.id}`);
    const reached = await until(`(() => { const b = ${q(`#comment-${last.id}`)}?.getBoundingClientRect(); return b && b.top >= 0 && b.bottom <= innerHeight; })()`, 6000);
    check(s, 'a guest’s link to an event’s comment opens Comments at it', reached && (await js(`${q('.page-head-tabs [aria-current]')}?.dataset.section`)) === 'comments', await js(`({ y: scrollY, tab: ${q('.page-head-tabs [aria-current]')}?.dataset.section })`));
    await go(`/events/${meetup.id}`);
    await until(q('.page-head-tabs [data-section="comments"]'), 6000);
    await sleep(500);
    await js(`window.e2eBlank = 0; (function look() { if (!${q('.page-head[data-subject="event"] h1')}) window.e2eBlank++; window.e2eLook = requestAnimationFrame(look); })()`);
    await send('Network.emulateNetworkConditions', { offline: false, latency: 400, downloadThroughput: -1, uploadThroughput: -1 });
    await clickOn('.page-head-tabs [data-section="comments"]');
    const came = await until(`location.pathname === '/events/${meetup.id}/comments' && ${q(`#comment-${last.id}`)}`, 6000);
    await sleep(900);
    await send('Network.emulateNetworkConditions', { offline: false, latency: 0, downloadThroughput: -1, uploadThroughput: -1 });
    const blank = await js(`cancelAnimationFrame(window.e2eLook), window.e2eBlank`);
    check(s, 'an event’s tab pressed by a guest keeps its header while the page is asked for', !!came && blank === 0, { came: !!came, blank });
    await api('DELETE', `/events/${meetup.id}`, undefined, author.token);

    // What the reader changed of their own is put back for the scenarios after these.
    await api('PATCH', `/profiles/${readerId}`, { about: readerMe.profiles[0].about ?? '' }, reader.token);
    if (!(await relation()).following) await api('POST', `/profiles/${authorId}/follow`, {}, reader.token);
}
