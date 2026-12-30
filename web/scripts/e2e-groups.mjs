// Stage 4e's browser checks (docs/web-member-groups.md), run by scripts/e2e.mjs
// with its tools (`t`); `E2E_ONLY=groups` runs them alone. A member finds
// groups and their own, joins, asks, cancels, accepts an invitation and
// leaves; reads a group's About, Members and Content; and a group's owner
// answers requests, changes roles, bans and lifts the ban, invites someone,
// makes an invite link that lets the member in, edits the group, creates and
// deletes one, and gives a group away.
//
// No accounts of its own (una-rs takes ten sign-ups an hour from one
// address, and the run is at that): the run's other member (Yuri) is the
// one who joins, its writer (Wanda) owns the groups, and its first member
// (Mira) is invited through the dialog. Each of the two signs in once in the
// browser; the run then moves between them with their cookies, and the
// session the scenario found (the owner's, after Studio's) is put back at
// the end, so no sign-in is added for it.

import { png } from './e2e-member.mjs';

export async function groupChecks(t) {
    const { API, api, alone, go, js, until, key, typeText, clickOn, check, ui, send, sleep, signInAs, clearSession, viewport, sent, words, focused, shot, tag, hold, pushPage, drawnAnew, stand, standProfile } = t;
    const s = 'groups';
    const owner = t.writer;
    const joiner = t.other;
    const invitee = t.member;
    const q = (selector) => `document.querySelector(${JSON.stringify(selector)})`;
    const count = (selector) => js(`document.querySelectorAll(${JSON.stringify(selector)}).length`);
    const textOf = (selector) => js(`${q(selector)}?.textContent.trim() ?? null`);
    const fill = (k, args = {}) => words[k].replace(/\{(\w+)\}/g, (_, a) => args[a] ?? `{${a}}`);
    const plural = (k, n) => {
        const m = words[k];
        const form = new RegExp(`${n === 1 ? 'one' : 'other'} \\{([^}]*)\\}`).exec(m);
        return form ? form[1].replace('#', String(n)) : m;
    };
    const asked = (pattern, from = 0) => sent.slice(from).filter((r) => pattern.test(r.url));
    const menu = async (within, value) => {
        await clickOn(`${within} [data-ui="menu-trigger"]`);
        // The menu's chunk loads on that first press (docs/web-ui-sdk.md, tier 3): on a slow runner a press before the
        // trigger is live opens nothing, and a person would press again.
        if (!(await until(`${q(`[data-ui="menu-item"][data-value="${value}"]`)}`, 4000))) {
            await clickOn(`${within} [data-ui="menu-trigger"]`);
            await until(`${q(`[data-ui="menu-item"][data-value="${value}"]`)}`, 8000);
        }
        const entries = await js(`[...document.querySelectorAll('[data-ui="menu-item"]')].map((e) => e.dataset.value)`);
        await clickOn(`[data-ui="menu-item"][data-value="${value}"]`);
        return entries;
    };
    /** What the menu within `within` offers, read and closed. */
    const entries = async (within) => {
        await clickOn(`${within} [data-ui="menu-trigger"]`);
        await until(q('[data-ui="menu-item"]'), 8000);
        const values = await js(`[...document.querySelectorAll('[data-ui="menu-item"]')].map((e) => e.dataset.value)`);
        await key('Escape');
        return values;
    };
    const rightClick = async (selector) => {
        const [x, y] = await js(`(() => { const r = ${q(selector)}.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
        await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y });
        await send('Input.dispatchMouseEvent', { type: 'mousePressed', x, y, button: 'right', clickCount: 1, buttons: 2 });
        await send('Input.dispatchMouseEvent', { type: 'mouseReleased', x, y, button: 'right', clickCount: 1 });
    };
    const typeInto = async (selector, text) => {
        await js(`${q(selector)}.focus()`);
        await typeText(text);
    };
    /** The browser's cookies, to come back to a session without signing in again. */
    const cookies = async () =>
        (await send('Network.getAllCookies')).result.cookies.map((c) => ({ name: c.name, value: c.value, domain: c.domain, path: c.path, secure: c.secure, httpOnly: c.httpOnly, ...(c.sameSite ? { sameSite: c.sameSite } : {}), ...(c.session ? {} : { expires: c.expires }) }));
    const become = async (jar, path) => {
        await send('Network.clearBrowserCookies');
        if (jar.length) await send('Network.setCookies', { cookies: jar });
        await go(path);
    };
    const found = await cookies();

    // ---------- What the owner made, through the API ----------
    const ids = {
        joiner: (await api('GET', '/me', undefined, joiner.token)).active_profile_id,
        invitee: (await api('GET', '/me', undefined, invitee.token)).active_profile_id,
    };
    const make = (body) => api('POST', '/groups', body, owner.token);
    const open = await make({ display_name: `Open circle ${tag}`, about: 'Readers who meet on Fridays.\nAll welcome.' });
    const asking = await make({ display_name: `Asking circle ${tag}`, join_policy: 'approval' });
    const inviting = await make({ display_name: `Invited circle ${tag}`, join_policy: 'invite', visibility: 'closed' });
    await api('POST', `/groups/${inviting.id}/invitations`, { profile_id: ids.joiner }, owner.token);
    const article = await api('POST', '/posts', { title: `An article of the circle ${tag}`, body_html: '<p>Read with us.</p>', context_id: open.id }, owner.token);
    // A cover wider than most and an event's taller: each card fills the same 16:9 room.
    const pictured = async (width, height) => {
        const form = new FormData();
        form.append('file', new Blob([png(width, height, [30, 120, 140])], { type: 'image/png' }), 'cover.png');
        const id = (await fetch(API + '/uploads', { method: 'POST', headers: { authorization: `Bearer ${owner.token}` }, body: form }).then((r) => r.json())).id;
        for (let i = 0; i < 60 && (await api('GET', `/media/${id}`, undefined, owner.token)).state !== 'ready'; i++) await sleep(100);
        return id;
    };
    await api('PUT', `/profiles/${open.id}/cover`, { media_id: await pictured(640, 240) }, owner.token);
    const meeting = await api('POST', '/events', { title: `A meeting of the circle ${tag}`, starts_at: new Date(Date.now() + 7 * 864e5).toISOString(), timezone: 'UTC', cover_media_id: await pictured(480, 320) }, owner.token);
    const asJoiner = (id) => api('GET', `/groups/${id}`, undefined, joiner.token);
    const header = '[data-ui="group-header"]';

    // ---------- The member who joins ----------
    await clearSession();
    await viewport(1280, 800);
    await signInAs(joiner);
    const yuri = await cookies();

    // Not an admin: the cover is only a picture.
    await go(`/groups/${open.id}`);
    const itsCover = await until(`${q(`${header} > .page-cover img`)} && ${q(`${header} [data-ui="menu-trigger"]`)}`, 8000);
    // A press before the trigger is live opens nothing.
    let menuOf = [];
    for (let i = 0; i < 3 && !menuOf.length; i++) menuOf = await entries(header);
    check(s, 'someone who may not edit a group has no button on its cover and no Edit group', itsCover && !(await js(`!!${ui('cover-change')}`)) && menuOf.includes('share') && !menuOf.some((v) => v?.endsWith('/edit')), { itsCover, menuOf });

    // Finding groups.
    let mark = sent.length;
    await go('/groups');
    const browser = await until(`${ui('group-list')}?.querySelector('[data-ui="group-card"]')`, 8000);
    check(s, "/groups is the member app's: a list to find groups, the member's own, and a way to create one", browser && (await js(`!${ui('not-here-yet')}`)) && (await js(`!!document.querySelector('.page-head [data-ui="page-header-action"][href="/groups/new"]')`)), await js(`document.title`));
    check(s, "and its first page came with the page: nothing asked of /groups for it", asked(/\/api\/v1\/groups\?/, mark).length === 0, asked(/\/api\/v1\/groups\?/, mark).map((r) => r.url));
    mark = sent.length;
    await clickOn('[data-ui="page-header-search"]');
    await until(ui('list-search-field'), 4000);
    await typeInto('[data-ui="list-search-field"]', 'circle');
    await until(`location.search === '?q=circle'`, 4000);
    await until(`[...document.querySelectorAll('[data-ui="group-card"]')].length === 3`, 6000);
    const searched = asked(/\/layout\/resolve/, mark).map((r) => new URLSearchParams(new URL(r.url).searchParams.get('path')?.split('?')[1] ?? '').get('q')).filter(Boolean);
    const names = await js(`[...document.querySelectorAll('[data-ui="group-card"] a.name')].map((a) => a.textContent)`);
    check(s, 'a search asks once typing pauses, and shows what it finds; the address keeps it', searched.join() === 'circle' && names.every((n) => n.includes(tag)), { searched, names });
    // Covers: the room is 16:9 whatever shape was uploaded, filled by the picture, and the same without one.
    const shape = (card) => js(`(() => { const c = document.querySelector('${card}'), w = c?.querySelector('.group-cover, .content-card-media'), i = w?.querySelector('img:not(.profile-card-face)'), r = w?.getBoundingClientRect(); return r && { ratio: Math.round((r.width / r.height) * 100) / 100, wide: Math.round(r.width), image: i?.currentSrc || i?.src || null, drawn: !!i?.offsetParent, filled: !!i && i.offsetWidth === w.clientWidth && i.offsetHeight === w.clientHeight && getComputedStyle(i).objectFit === 'cover', monogram: !!w.querySelector('.profile-card-monogram')?.offsetParent }; })()`);
    const groupCard = (id) => `[data-ui="group-card"][data-id="${id}"]`;
    const covers = { wide: await shape(groupCard(open.id)), none: await shape(groupCard(asking.id)) };
    check(s, 'a group’s card is 16:9, filled by a cover of another shape, and as tall with its first letter without one', Math.abs(covers.wide?.ratio - 16 / 9) < 0.03 && covers.wide.filled && covers.wide.drawn && !covers.wide.monogram && Math.abs(covers.none?.ratio - 16 / 9) < 0.03 && covers.none.monogram && !covers.none.image, covers);
    const heldImages = [];
    const restore = alone('Fetch.requestPaused', (p) => void heldImages.push(p.requestId));
    await send('Fetch.enable', { patterns: [{ urlPattern: '*/api/v1/images/*' }] });
    await go('/groups?q=circle');
    await until(`${q(`${groupCard(open.id)} .group-cover`)}`, 8000);
    await sleep(300);
    const room = await shape(groupCard(open.id));
    for (const requestId of heldImages) await send('Fetch.continueRequest', { requestId });
    await send('Fetch.disable');
    restore();
    check(s, 'and the card keeps that room before the cover has come, so nothing under it moves', heldImages.length > 0 && room?.ratio === covers.wide.ratio, { room, held: heldImages.length });
    await viewport(390, 844);
    await sleep(200);
    const phoneCard = await shape(groupCard(open.id));
    check(s, 'a phone’s row has the group’s face, not its cover', phoneCard?.wide === 48 && !phoneCard.drawn && phoneCard.monogram, phoneCard);
    await viewport(1280, 800);
    await go('/events');
    await until(q(`.content-card[data-id="${meeting.id}"]`), 8000);
    const eventCard = await shape(`.content-card[data-id="${meeting.id}"]`);
    check(s, 'an event’s card is 16:9 and filled too', Math.abs(eventCard?.ratio - 16 / 9) < 0.03 && eventCard.filled, eventCard);
    await viewport(390, 844);
    await sleep(200);
    const thumb = await js(`(() => { const w = document.querySelector('.content-card[data-id="${meeting.id}"] .content-card-media'), i = w.querySelector('img').getBoundingClientRect(), r = w.getBoundingClientRect(); return { room: [Math.round(r.width), Math.round(r.height)], image: [Math.round(i.width), Math.round(i.height)] }; })()`);
    check(s, 'and fills its square in a phone’s row', thumb.room.join() === '56,56' && thumb.image.join() === '56,56', thumb);
    await viewport(1280, 800);
    await go('/groups?q=circle');
    await until(q('[data-ui="group-list"]'), 8000);
    const guestGroups = await fetch(API.replace(/\/api\/v1$/, '') + '/groups', { headers: { accept: 'text/html' } }).then((r) => r.text());
    // A guest's page of each context, from the server: Back alone before the picture, no places, and the desktop app known before the first paint.
    const guestHeads = {};
    for (const path of [`/groups/${open.id}`, `/people/${ids.joiner}`, `/events/${meeting.id}`]) {
        const html = await fetch(API.replace(/\/api\/v1$/, '') + path, { headers: { accept: 'text/html' } }).then((r) => r.text());
        const top = html.slice(html.indexOf('class="page-head'), html.indexOf('</header>', html.indexOf('class="page-head')));
        guestHeads[path.split('/')[1]] = { places: /page-head-crumb|item-up/.test(top), back: top.indexOf('up-back') > 0 && top.indexOf('up-back') < top.indexOf('page-head-face'), app: html.slice(0, html.indexOf('</head>')).includes("'__TAURI_INTERNALS__'in window") };
    }
    check(s, 'a guest’s page of a group, a person and an event has Back before its picture, and no breadcrumb', Object.values(guestHeads).every((h) => !h.places && h.back && h.app), guestHeads);
    check(s, 'a guest’s HTML has the cover, in the card’s own frame', /class="profile-card-media group-cover[^"]*"[^>]*><img class="profile-card-cover" src="\/api\/v1\/images\/\d+\?size=medium"/.test(guestGroups), guestGroups.match(/profile-card-cover[^>]*/g));
    // A card's way in is its row's action (the `group_row` menu, docs/web-frame.md, "Row actions").
    const cardAction = (id) => `[data-ui="group-card"][data-id="${id}"] [data-ui="row-action"][data-action="groups.join"]`;
    const cardJoin = (id) => js(`${q(cardAction(id))}?.textContent ?? null`);
    const offers = { open: await cardJoin(open.id), asking: await cardJoin(asking.id), inviting: await cardJoin(inviting.id) };
    check(s, "a card offers a way in by the group's policy: Join, Ask to join, and an invitation to accept where only one lets one in", offers.open === words['row_action.groups.join.join'] && offers.asking === words['row_action.groups.join.ask'] && offers.inviting === words['row_action.groups.join.accept'], offers);
    // Asked from the card, then withdrawn by pressing it again: the request shows at once and una-rs agrees.
    await clickOn(cardAction(asking.id));
    await until(`${q(cardAction(asking.id))}?.dataset.state === 'requested'`, 4000);
    await sleep(400);
    const askedFromCard = { pressed: await js(`${q(cardAction(asking.id))}?.getAttribute('aria-pressed')`), text: await cardJoin(asking.id), focus: await js(`document.activeElement === ${q(cardAction(asking.id))}`), status: (await asJoiner(asking.id)).viewer?.status };
    check(s, 'Ask to join on a card: Requested, pressed, focus kept, and the request is una-rs’s', askedFromCard.pressed === 'true' && askedFromCard.text === words['row_action.groups.join.requested'] && askedFromCard.focus && askedFromCard.status === 'pending', askedFromCard);
    await key('Enter');
    await until(`${q(cardAction(asking.id))}?.dataset.state === 'ask'`, 4000);
    await sleep(400);
    check(s, 'and pressed again, by keyboard, the request is withdrawn', (await cardJoin(asking.id)) === words['row_action.groups.join.ask'] && !(await asJoiner(asking.id)).viewer, (await asJoiner(asking.id)).viewer);
    // Yours: the section's tab in the header. It keeps the words, and searches the member's own by them.
    const yours = '[data-ui="page-tab"][href^="/groups?show=mine"]';
    await clickOn(yours);
    await until(`location.search === '?show=mine&q=circle' && ${ui('group-list')}?.dataset.show !== 'all'`, 4000);
    await sleep(300);
    const mineFound = await js(`({ field: ${ui('list-search-field')}?.value, cards: [...document.querySelectorAll('[data-ui="group-card"] a.name')].map((a) => a.textContent), said: ${ui('group-list-status')}?.textContent })`);
    check(s, 'Your groups keeps the words, finds the member’s own by them and says so, not how many the site has', mineFound.field === 'circle' && mineFound.cards.every((n) => n.toLowerCase().includes('circle')) && !!mineFound.said, mineFound);
    await clickOn('[data-ui="list-search-clear"]');
    await until(`location.search === '?show=mine'`, 4000);
    // After the notifications' scenario the member owns a group of its; without it, none.
    const theirs = (await api('GET', '/me/groups', undefined, joiner.token)).map((g) => g.id);
    await until(theirs.length ? `document.querySelectorAll('[data-ui="group-card"] [data-ui="group-card-standing"]').length === ${theirs.length}` : ui('list-empty'), 6000);
    const shownMine = await js(`[...document.querySelectorAll('[data-ui="group-card"]')].map((c) => [c.dataset.id, c.querySelector('[data-ui="group-card-standing"]')?.dataset.status])`);
    check(
        s,
        '"Your groups" lists the groups the member is in, each with their role, and says so when there are none',
        theirs.length ? shownMine.map((x) => x[0]).join() === theirs.join() && shownMine.every((x) => x[1] === 'active') : (await textOf('[data-ui="list-empty"]')) === words['web.groups.list.mine_empty'],
        { theirs, shownMine },
    );

    // An open group: join, then leave.
    await go(`/groups/${open.id}`);
    await until(`${q(`${header}[data-standing="outside"] [data-ui="group-join"]`)}`, 8000);
    const outside = await js(`(() => { const h = ${q(header)}; return { h1: h.querySelector('h1')?.textContent, about: h.textContent.includes('Readers who meet on Fridays'), count: h.querySelector('[data-ui="group-count"]')?.textContent, join: h.querySelector('[data-ui="group-join"]')?.textContent, invite: !!h.querySelector('[data-ui="group-invite"]'), chat: !!h.querySelector('[data-ui="group-chat"]'), sections: [...h.querySelectorAll('[data-ui="group-sections"] a')].map((a) => [a.dataset.section, a.getAttribute('aria-current')]) }; })()`);
    check(
        s,
        "an outsider's header: the name as the page's heading, the count, Join, and the sections with the timeline current; nothing a member does, and not the description (About's)",
        outside.h1 === open.display_name && !outside.about && outside.count === plural('web.groups.members', 1) && outside.join === words['web.groups.join'] && !outside.invite && !outside.chat && outside.sections.map((x) => x[0]).join() === 'timeline,about,members,content' && outside.sections[0][1] === 'page',
        outside,
    );
    // Who the page is about says where one is: no places before it, and Back only where no browser's own is beside it.
    const wayBack = () => js(`(() => { const h = ${q(header)}, b = h.querySelector('[data-ui="item-back"]'), f = h.querySelector('.page-head-face').getBoundingClientRect(), r = b?.getBoundingClientRect(); return { places: h.querySelectorAll('.page-head-crumb').length, back: !!b?.offsetParent, href: b?.getAttribute('href'), face: Math.round(f.left - h.getBoundingClientRect().left), before: !!r && r.right <= f.left + 9 && Math.abs(r.top + r.height / 2 - (f.top + f.height / 2)) <= 1, sideways: document.documentElement.scrollWidth - document.documentElement.clientWidth }; })()`);
    const wide = await wayBack();
    await viewport(320, 700);
    await sleep(300);
    const narrow = await wayBack();
    await viewport(1280, 800);
    await sleep(300);
    check(s, 'a group’s header has no breadcrumb, and Back on a phone alone, on the line of the group’s picture', !wide.places && !wide.back && wide.face === 0 && !narrow.places && narrow.back && narrow.href === '/groups' && narrow.before && narrow.sideways === 0, { wide, narrow });
    // una-rs's own desktop app has no browser around the page, whoever reads it: Back is there from the first paint.
    const { result: asApp } = await send('Page.addScriptToEvaluateOnNewDocument', { source: 'window.__TAURI_INTERNALS__ = {}' });
    await go(`/groups/${open.id}`);
    await until(`${q(`${header} [data-ui="group-join"]`)}`, 8000);
    const inApp = await wayBack();
    await send('Page.removeScriptToEvaluateOnNewDocument', { identifier: asApp.identifier });
    await go(`/groups/${open.id}`);
    await until(`${q(`${header} [data-ui="group-join"]`)}`, 8000);
    check(s, 'and the desktop app keeps Back at any width', inApp.back && inApp.before && !inApp.places, inApp);
    const noComposer = await js(`${q('[data-ui="composer-slot"]')}?.hidden ?? true`);
    await clickOn('[data-ui="group-join"]');
    await until(`${q(`${header}[data-standing="member"]`)}`, 8000);
    await until(`${q('[data-ui="composer-slot"]')}?.hidden === false`, 8000);
    const joined = await asJoiner(open.id);
    const after = await js(`(() => { const h = ${q(header)}; return { count: h.querySelector('[data-ui="group-count"]')?.textContent, role: h.querySelector('[data-ui="group-role"]')?.textContent, chat: !!h.querySelector('[data-ui="group-chat"]'), invite: !!h.querySelector('[data-ui="group-invite"]') }; })()`);
    check(s, 'Join makes them a member at once: the count, their role, Group chat and Invite, and the composer above the timeline', noComposer && joined.viewer?.status === 'active' && joined.member_count === 2 && after.count === plural('web.groups.members', 2) && after.role === words['web.groups.role.member'] && after.chat && after.invite, { after, status: joined.viewer?.status });
    // What a member sees of the group has changed, so the page is read again and its header drawn anew, which puts focus
    // on that button once more (src/groups/header.tsx, `refocus`): between the two it is on the page.
    const refocused = await until(`document.activeElement?.closest('[data-ui="group-actions"]')`, 8000);
    check(s, 'focus is on the button that took the place of the one pressed', refocused, await focused());
    const offeredThem = await menu(header, 'leave');
    check(s, 'the menu has the rest: Share, Leave and Report', offeredThem.join() === 'share,leave,report', offeredThem);
    await until(ui('group-leave-form'), 6000);
    const asks = await js(`({ title: ${ui('prompt')}?.querySelector('.ui-dialog-title')?.textContent, text: ${ui('prompt')}?.querySelector('.ui-dialog-description')?.textContent, focus: document.activeElement?.dataset.ui })`);
    check(s, 'Leave asks first, saying what coming back takes, with focus on Cancel', asks.title === fill('web.groups.leave.title', { name: open.display_name }) && asks.text === words['web.groups.leave.text.open'] && asks.focus === 'group-leave-cancel', asks);
    await clickOn('[data-ui="group-leave-confirm"]');
    await until(`${q(`${header}[data-standing="outside"]`)}`, 8000);
    check(s, 'and leaving takes them out', (await asJoiner(open.id)).viewer === null && (await js(`${q('[data-ui="composer-slot"]')}?.hidden ?? true`)), (await asJoiner(open.id)).viewer);

    // A group that needs approval: ask, then cancel, then ask again for the owner to answer.
    await go(`/groups/${asking.id}`);
    await until(`${q(`${header} [data-ui="group-join"][data-join="ask"]`)}`, 8000);
    await clickOn('[data-ui="group-join"]');
    await until(`${q(`${header}[data-standing="pending"]`)}`, 8000);
    const pending = await js(`({ cancel: ${q('[data-ui="group-leave"][data-leave="cancel"]')}?.textContent, note: ${ui('group-pending')}?.textContent })`);
    check(s, 'Ask to join sends a request: the header then offers Cancel request and says it waits', pending.cancel === words['web.groups.cancel_request'] && pending.note === words['web.groups.pending'] && (await asJoiner(asking.id)).viewer?.status === 'pending', pending);
    await clickOn('[data-ui="group-leave"]');
    await until(`${q(`${header}[data-standing="outside"]`)}`, 8000);
    check(s, 'Cancel request withdraws it, with no question', (await asJoiner(asking.id)).viewer === null, (await asJoiner(asking.id)).viewer);
    await clickOn('[data-ui="group-join"]');
    await until(`${q(`${header}[data-standing="pending"]`)}`, 8000);

    // An invitation: Accept.
    await go(`/groups/${inviting.id}`);
    await until(ui('group-invitation'), 8000);
    const invitation = await js(`({ words: ${ui('group-invitation')}.querySelector('p').textContent, buttons: [...${ui('group-invitation')}.querySelectorAll('button')].map((b) => b.textContent) })`);
    check(s, 'an invitation is a line of its own, with Accept and Decline', invitation.words === words['web.groups.invited'] && invitation.buttons.join() === [words['web.groups.accept'], words['web.groups.decline']].join(), invitation);
    // Scrolled, it doesn't stay over the page: Accept is in the compact line and Decline in the menu.
    await js(`${q('.layout-main')}.style.minHeight = '3000px'; scrollTo(0, 600)`);
    await until(`${q(`${header}[data-compact]`)}`, 3000);
    await sleep(300);
    const slim = await js(`({ height: ${q(header)}.offsetHeight, invitation: !!${ui('group-invitation')}?.offsetParent, accept: ${q(`${header} .page-head-actions [data-ui="group-join"]`)}?.textContent.trim() })`);
    const slimMenu = await entries(header);
    check(s, 'compact, the header is one line and the tabs, with Accept in it and Decline in its menu', !slim.invitation && slim.height < 100 && slim.accept === words['web.groups.accept'] && slimMenu.includes('decline'), { ...slim, slimMenu });
    await js(`scrollTo(0, 0)`);
    await go(`/groups/${inviting.id}`);
    await until(ui('group-invitation'), 8000);
    await clickOn('[data-ui="group-invitation"] [data-ui="group-join"]');
    await until(`${q(`${header}[data-standing="member"]`)}`, 8000);
    check(s, 'Accept makes them a member of a group no one joins by themselves', (await asJoiner(inviting.id)).viewer?.status === 'active' && (await js(`!${ui('group-invitation')}`)), (await asJoiner(inviting.id)).viewer);

    // The sections.
    await go(`/groups/${open.id}`);
    await until(`${q(header)}`, 8000);
    mark = sent.length;
    await clickOn('[data-ui="group-sections"] a[data-section="about"]');
    await until(ui('group-about'), 8000);
    const about = await js(`({ path: location.pathname, current: ${q('[data-ui="group-sections"] a[aria-current="page"]')}?.dataset.section, text: ${q('.group-about-text')}?.textContent, join: ${q('[data-fact="join_policy"]')}?.textContent, h1: document.querySelector('main h1')?.textContent, title: document.title })`);
    check(s, 'About is an address of its own under the same header: the description whole, and who may join, post and see', about.path === `/groups/${open.id}/about` && about.current === 'about' && about.text === 'Readers who meet on Fridays.\nAll welcome.' && about.join === words['form.groups.join_policy.open'] && about.h1 === open.display_name && about.title.includes(fill('web.groups.title', { section: words['web.groups.section.about'], name: open.display_name })), about);
    check(s, 'and moving to it asks only for the group and nothing of the layout', asked(/\/api\/v1\/layout\/resolve/, mark).length === 0, asked(/\/api\/v1\//, mark).map((r) => r.url.split('/api/v1')[1]));
    await clickOn('[data-ui="group-sections"] a[data-section="members"]');
    await until(`${q('[data-ui="group-member"]')}`, 8000);
    const members = await js(`({ rows: [...document.querySelectorAll('[data-ui="group-member"]')].map((r) => [r.dataset.id, r.dataset.role]), tabs: !!${ui('group-member-tabs')}, menus: document.querySelectorAll('[data-ui="group-member"] [data-ui="menu-trigger"]').length, chip: ${q('[data-ui="group-member-role"]')}?.textContent })`);
    check(s, 'Members lists who is in, with the owner marked; someone who moderates nothing has no other lists and no tools', members.rows.length === 1 && members.rows[0][1] === 'owner' && members.chip === words['web.groups.role.owner'] && !members.tabs && members.menus === 0, members);
    await clickOn('[data-ui="group-sections"] a[data-section="content"]');
    await until(`${q('[data-ui="group-content-row"]')}`, 8000);
    const rows = await js(`[...document.querySelectorAll('[data-ui="group-content-row"]')].map((r) => [r.dataset.id, r.querySelector('a.title').textContent, r.querySelector('a.title').getAttribute('href')])`);
    check(s, "Content lists what was posted in the group, each kind by its own list, a row leading to the item", rows.length === 1 && rows[0][1] === article.title && rows[0][2] === `/posts/${article.id}` && asked(/\/api\/v1\/posts\?context=/, mark).length === 1, rows);
    await clickOn('[data-ui="group-content-kinds"] a[data-kind="discussions"]');
    await until(ui('group-content-empty'), 8000);
    check(s, 'another kind is its own address, and says when there is nothing', (await js('location.search')) === '?kind=discussions' && (await textOf('[data-ui="group-content-empty"]')) === words['web.groups.content.empty'], await js('location.search'));
    await go(`/groups/${open.id}/edit`);
    await until(ui('group-settings-denied'), 8000);
    check(s, "Settings isn't a section for a member who may not edit, and its address says so", (await js(`!${q('[data-ui="group-sections"] a[data-section="settings"]')}`)) && (await js(`!${ui('group-form')}`)), await textOf('[data-ui="group-settings-denied"]'));

    // Report: the dialog items are reported with, sent as a report of the group (docs/api-shared.md, "Reports").
    await go(`/groups/${open.id}`);
    await until(q(`${header} [data-ui="menu-trigger"]`), 8000);
    mark = sent.length;
    await menu(header, 'report');
    await until(ui('report-form'), 6000);
    const reportAsk = await js(`({ title: ${q('[data-ui="prompt"] .ui-dialog-title')}?.textContent, reasons: document.querySelectorAll('[data-ui="report-form"] input[name=reason]').length })`);
    await js(`${ui('report-form')}.querySelector('input[value=spam]').click()`);
    await js(`${ui('report-form')}.querySelector('textarea').focus()`);
    await typeText('An e2e report of a group');
    await clickOn('[data-ui="report-submit"]');
    const reportClosed = await until(`!${ui('report-form')}`, 8000);
    const reportSent = asked(/\/api\/v1\/reports$/, mark).filter((r) => r.method === 'POST').length;
    check(s, 'Report in the header’s menu: the dialog items are reported with, sent once as a report of the group, focus back on the menu', reportAsk.title === words['web.report.title'] && reportAsk.reasons === 8 && reportClosed && reportSent === 1 && (await js(`document.activeElement?.dataset.ui`)) === 'menu-trigger', { reportAsk, reportClosed, reportSent, focus: await focused() });
    await menu(header, 'report');
    await until(ui('report-form'), 6000);
    await clickOn('[data-ui="report-submit"]');
    await until(ui('report-error'), 6000);
    check(s, 'a second report of the group is refused in the dialog, in the catalog’s words', (await textOf('[data-ui="report-error"]')) === words['problem.already_reported'], await textOf('[data-ui="report-error"]'));
    await key('Escape');
    await until(`!${ui('report-form')}`, 4000);

    // The group's conversation, as a link to the messenger.
    await go(`/groups/${inviting.id}`);
    await until(ui('group-chat'), 8000);
    mark = sent.length;
    await clickOn('[data-ui="group-chat"]');
    await until(`/^\/messages\/\d+$/.test(location.pathname)`, 8000);
    check(s, "Group chat opens the group's conversation for the member and goes to the messenger", asked(new RegExp(`/api/v1/groups/${inviting.id}/conversation$`), mark).some((r) => r.method === 'PUT') && /^\/messages\/\d+$/.test(await js('location.pathname')), await js('location.pathname'));

    // ---------- The owner ----------
    await clearSession();
    await signInAs(owner);
    const wanda = await cookies();

    // Requests: approve on the row.
    await go(`/groups/${asking.id}/members`);
    await until(ui('group-member-tabs'), 8000);
    const tabs = await js(`[...document.querySelectorAll('[data-ui="group-member-tabs"] a')].map((a) => a.dataset.status)`);
    check(s, "a moderator's Members has who asked, who was invited and who is banned, each a list of its own", tabs.join() === 'active,pending,invited,banned', tabs);
    check(s, 'the owner has Edit group in the menu, and no Report on their own group', (await entries(header)).join() === `/groups/${asking.id}/edit,share`, await textOf('[data-ui="group-actions"]'));
    await clickOn('[data-ui="group-member-tabs"] a[data-status="pending"]');
    await until(`${q(`[data-ui="group-member"][data-id="${ids.joiner}"] [data-ui="group-approve"]`)}`, 8000);
    check(s, 'a request has Approve and Decline on its row, named for whom', (await js(`${q('[data-ui="group-approve"]')}.getAttribute('aria-label')`)) === fill('web.groups.member.approve_who', { name: joiner.name }), await js(`location.search`));
    await clickOn(`[data-ui="group-member"][data-id="${ids.joiner}"] [data-ui="group-approve"]`);
    await until(`!${q(`[data-ui="group-member"][data-id="${ids.joiner}"]`)}`, 8000);
    check(s, 'Approve lets them in and takes the row out of the requests', (await asJoiner(asking.id)).viewer?.status === 'active' && (await until(ui('group-members-empty'), 4000)), (await asJoiner(asking.id)).viewer);

    // A member's menu: a role, a ban, the ban lifted.
    await clickOn('[data-ui="group-member-tabs"] a[data-status="active"]');
    const row = `[data-ui="group-member"][data-id="${ids.joiner}"]`;
    await until(`${q(row)}`, 8000);
    const offered = await menu(row, 'make_moderator');
    check(s, "the owner's menu on a member: every role below the owner's, giving the group away, remove and ban", offered.join() === 'make_admin,make_moderator,make_owner,remove,ban', offered);
    await until(`${q(`${row}[data-role="moderator"]`)}`, 8000);
    const role = (await api('GET', `/groups/${asking.id}/members`, undefined, owner.token)).items.find((m) => m.profile.id === ids.joiner)?.role;
    check(s, 'a role is changed at once, and the row says it', role === 'moderator' && (await textOf(`${row} [data-ui="group-member-role"]`)) === words['web.groups.role.moderator'], role);
    await menu(row, 'ban');
    await until(ui('group-confirm'), 6000);
    const banAsk = await js(`({ title: ${ui('prompt')}?.querySelector('.ui-dialog-title')?.textContent, focus: document.activeElement?.dataset.ui })`);
    check(s, 'Ban asks first, naming whom and where, with focus on Cancel', banAsk.title === fill('web.groups.member.ask.ban', { name: joiner.name, group: asking.display_name }) && banAsk.focus === 'confirm-cancel', banAsk);
    await clickOn('[data-ui="confirm-ok"]');
    await until(`!${q(row)} && !${ui('group-confirm')}`, 8000);
    check(s, 'and the ban takes them out of the group and the list', (await asJoiner(asking.id)).viewer?.status === 'banned', (await asJoiner(asking.id)).viewer);
    await clickOn('[data-ui="group-member-tabs"] a[data-status="banned"]');
    await until(`${q(`${row} [data-ui="menu-trigger"]`)}`, 8000);
    const banned = await menu(row, 'unban');
    await until(`!${q(row)}`, 8000);
    check(s, 'a ban is lifted from the Banned list', banned.join() === 'unban' && (await asJoiner(asking.id)).viewer === null, banned);

    // Inviting someone, and an invite link.
    await go(`/groups/${open.id}`);
    await until(ui('group-invite'), 8000);
    await clickOn('[data-ui="group-invite"]');
    await until(ui('group-invite-form'), 6000);
    await typeInto('[data-ui="group-invite-search"]', invitee.name.split(' ')[0]);
    await until(`${q(`[data-ui="group-invite-found"] li[data-id="${ids.invitee}"] [data-ui="group-invite-send"]`)}`, 8000);
    const invitedRow = `[data-ui="group-invite-found"] li[data-id="${ids.invitee}"]`;
    const laid = await js(`(() => {
        const li = ${q(invitedRow)}, r = li.getBoundingClientRect();
        const name = [...li.querySelectorAll('*')].find((e) => !e.children.length && e.textContent.trim() === ${JSON.stringify(invitee.name)})?.getBoundingClientRect();
        const b = li.querySelector('[data-ui="group-invite-send"]').getBoundingClientRect();
        return { face: !!li.querySelector('.person-row-avatar'), apart: !!name && b.left - name.right > 8, end: Math.abs(r.right - b.right) < 2 };
    })()`);
    check(s, 'someone found to invite is a row as in Members: the picture, the name, and Invite at its end', laid.face && laid.apart && laid.end, laid);
    // Refused first (someone made a member meanwhile), then sent.
    const real = alone('Fetch.requestPaused', (p) =>
        void send('Fetch.fulfillRequest', { requestId: p.requestId, responseCode: 409, responseHeaders: [{ name: 'content-type', value: 'application/problem+json' }], body: Buffer.from('{"code":"already_member","status":409}').toString('base64') }),
    );
    await send('Fetch.enable', { patterns: [{ urlPattern: '*/api/v1/groups/*/invitations' }] });
    await clickOn(`${invitedRow} [data-ui="group-invite-send"]`);
    await until(q(`${invitedRow} [data-ui="group-invite-error"]`), 8000);
    const refusedRow = await js(`({ says: ${q(`${invitedRow} [data-ui="group-invite-error"]`)}?.textContent.trim(), sent: !!${q(`${invitedRow} [data-ui="group-invite-done"]`)}, focus: document.activeElement?.dataset.ui })`);
    await send('Fetch.disable');
    real();
    check(s, 'an invitation refused is said in the row, and nothing says it was sent', !!refusedRow.says && !refusedRow.sent && refusedRow.focus === 'group-invite-send', refusedRow);
    await clickOn(`${invitedRow} [data-ui="group-invite-send"]`);
    await until(`${q(`[data-ui="group-invite-found"] li[data-id="${ids.invitee}"] [data-ui="group-invite-done"]`)}`, 8000);
    const invited = await api('GET', `/groups/${open.id}`, undefined, invitee.token);
    check(s, 'Invite finds people by name and invites one, the row then saying so', invited.viewer?.status === 'invited' && !(await js(`!!${q(`${invitedRow} [data-ui="group-invite-error"]`)}`)), invited.viewer);
    const focusNow = () => js(`document.activeElement?.dataset.ui ?? document.activeElement?.tagName`);
    const afterInvite = await focusNow();
    await clickOn('[data-ui="group-link-make"]');
    await until(ui('group-link-url'), 8000);
    const afterMake = await focusNow();
    await clickOn('[data-ui="group-link-revoke"]');
    await until(ui('group-link-make'), 8000);
    const afterRevoke = await focusNow();
    check(s, "focus goes to what took a pressed button's place: the row's Invited, the link made, Make a link again", afterInvite === 'group-invite-done' && afterMake === 'group-link-url' && afterRevoke === 'group-link-make', { afterInvite, afterMake, afterRevoke });
    await clickOn('[data-ui="group-link-make"]');
    await until(ui('group-link-url'), 8000);
    const link = await js(`${ui('group-link-url')}.value`);
    const token = new URL(link).searchParams.get('token');
    check(s, 'a moderator makes an invite link there, shown once to copy', new URL(link).pathname === `/groups/${open.id}/join` && !!token && (await js(`${ui('group-link-url')}.readOnly`)), link);
    await key('Escape');
    await until(`!${ui('group-invite-form')}`, 6000);
    check(s, 'Escape closes the dialog, and focus goes back to Invite', (await js(`document.activeElement?.dataset.ui`)) === 'group-invite', await focused());

    // Its cover is changed on itself, by its admins: placed in the frame first; focus comes back to the button.
    const give = async (selector, name, base64) =>
        js(`(() => { const b = atob('${base64}'); const a = new Uint8Array(b.length); for (let i = 0; i < b.length; i++) a[i] = b.charCodeAt(i);
            const dt = new DataTransfer(); dt.items.add(new File([a], ${JSON.stringify(name)}, { type: 'image/png' }));
            const input = ${q(selector)}; input.files = dt.files; input.dispatchEvent(new Event('change', { bubbles: true })); })()`);
    const newCover = png(640, 360, [160, 60, 40]).toString('base64');
    // Opened from the list, so that the stream answers it: a newer copy of the page comes of itself.
    const itsCard = `[data-ui="group-list"] .name[href="/groups/${open.id}"]`;
    await go('/groups?q=circle');
    await until(q(itsCard), 8000);
    await sleep(1500);
    await clickOn(itsCard);
    await until(`${ui('cover-change')} && ${q(`${header} > .page-cover img`)}?.complete`, 8000);
    const coverPaths = () => js(`${q(`${header} > .page-cover img`)}?.getAttribute('src').split('?')[0] ?? null`);
    const hadCover = await coverPaths();
    const onIt = await js(`(() => { const c = ${q(`${header} > .page-cover`)}, b = ${ui('cover-change')}, r = c.getBoundingClientRect(), i = b.getBoundingClientRect(); return { words: b.textContent.trim(), inside: i.left >= r.left && i.right <= r.right && i.top >= r.top && i.bottom <= r.bottom, hidden: !!b.closest('[aria-hidden="true"]') }; })()`);
    const elsewhere = async (display_name) => {
        await api('PATCH', `/groups/${open.id}`, { display_name }, owner.token);
        await js(`document.dispatchEvent(new Event('visibilitychange'))`);
    };
    // Drawn anew when a page of other blocks comes: without its composer, or with it again. What is shown is looked at,
    // not counted: the stream may answer the page as it is in between, and one like it is put in place, drawing nothing.
    const composed = () => js(`!!${ui('compose-open')}`);
    const pushAnother = async (shown) => pushPage(`/groups/${open.id}`, (shown ?? (await composed())) ? 'timeline.post' : null);
    // Drawn anew when nothing holds it, which is what the checks below hold back.
    const pushed = await pushAnother();
    check(s, 'a newer page of other blocks is drawn anew', pushed && (await drawnAnew(4000)));
    await sleep(1000);
    // The browser's own picker, which stays shut here: drawn anew under it, the page would lose what it answers.
    await send('Page.setInterceptFileChooserDialog', { enabled: true });
    await clickOn('[data-ui="cover-change"]');
    await pushAnother();
    const redrawn = await drawnAnew(1500);
    await give('[data-ui="cover-change-file"]', 'gave-up.png', newCover);
    const framed = await until(ui('cover-crop-stage'), 8000);
    await sleep(300);
    await key('Escape');
    const after1 = await drawnAnew(6000);
    check(s, 'one that comes while a picture is being chosen for the cover waits: the one chosen is placed all the same', !redrawn && framed && after1, { redrawn, framed, after: after1 });
    await sleep(1000);
    // The picker given up, too.
    await clickOn('[data-ui="cover-change"]');
    await pushAnother();
    const waited = !(await drawnAnew(1500));
    await js(`${ui('cover-change-file')}.dispatchEvent(new Event('cancel'))`);
    const shownNow = await drawnAnew(6000);
    check(s, 'and with the picker given up, it is drawn', waited && shownNow, { waited, shownNow });
    await send('Page.setInterceptFileChooserDialog', { enabled: false });
    // The page as una-rs has it again, which a newer copy is put in the place of: one of other blocks waits to be drawn.
    if (!(await composed())) {
        await pushAnother();
        await drawnAnew(4000);
        await sleep(1000);
    }
    // The group renamed elsewhere, twice: the header says so each time, and what is open on the page stays open.
    await js(`window.__page = ${ui('member-page')}; ${ui('cover-change')}.focus()`);
    await give('[data-ui="cover-change-file"]', 'gave-up.png', newCover);
    await until(ui('cover-crop-stage'), 8000);
    await sleep(300);
    const called = (n) => until(`${q(`${header} h1`)}?.textContent === ${JSON.stringify(n)}`, 6000);
    const renamed = `Open circle ${tag} again`;
    await elsewhere(renamed);
    const once = await called(renamed);
    await elsewhere(open.display_name);
    const twice = await called(open.display_name);
    const same = await js(`${ui('member-page')} === window.__page && !!${ui('cover-crop-stage')}`);
    await key('Escape');
    await until(`!${ui('cover-crop-stage')}`, 4000);
    await until(`document.activeElement?.dataset.ui === 'cover-change'`, 3000);
    const gaveUp = { cover: await coverPaths(), focus: await js(`document.activeElement?.dataset.ui`) };
    check(s, 'a group renamed elsewhere is renamed in the header each time, the page not drawn anew: a cover being placed stays open', once && twice && same, { once, twice, same });
    await give('[data-ui="cover-change-file"]', 'cover.png', newCover);
    await until(ui('cover-crop-stage'), 8000);
    await sleep(300);
    await clickOn('[data-ui="cover-crop-apply"]');
    await until(`${q(`${header} > .page-cover img`)}?.getAttribute('src').split('?')[0] !== ${JSON.stringify(hadCover)} && !${ui('cover-crop-stage')} && ${ui('cover-change')}.getAttribute('aria-disabled') !== 'true'`, 12000);
    const nowCover = (await api('GET', `/groups/${open.id}`, undefined, owner.token)).cover;
    check(s, 'an admin changes the cover on the cover itself: given up it stays, applied it is the new one at once', onIt.words === words['web.profile.cover.change'] && onIt.inside && !onIt.hidden && gaveUp.cover === hadCover && gaveUp.focus === 'cover-change' && nowCover !== hadCover && (await coverPaths()) === nowCover, { onIt, gaveUp, hadCover, nowCover });
    // Another of the site's pages and Back: the page this tab holds has the new one.
    await clickOn('[data-ui="group-sections"] a[data-section="about"]');
    await until(`location.pathname === '/groups/${open.id}/about' && ${ui('cover-change')}`, 8000);
    await js(`history.back()`);
    await until(`location.pathname === '/groups/${open.id}' && ${ui('cover-change')}`, 8000);
    check(s, 'and Back to the group shows it still', (await coverPaths()) === nowCover, await coverPaths());

    // Edit group, in the menu, is its Settings, which don't show the composer: whether the page has it is seen before.
    const hadComposer = await until(ui('compose-open'), 2000);
    await menu(header, `/groups/${open.id}/edit`);
    const editing = await until(`location.pathname === '/groups/${open.id}/edit' && ${ui('group-form')}`, 8000);
    check(s, 'Edit group in the menu opens the group’s settings', editing, await js('location.pathname'));
    // Settings left while a cover is being placed, with another page waiting: it waits for the cover too.
    await until(q('[data-ui="group-form"] [data-ui="profile-cover-pick"]'), 8000);
    await pushAnother(hadComposer);
    await sleep(800);
    await give('[data-ui="cover-change-file"]', 'left.png', newCover);
    await until(ui('cover-crop-stage'), 8000);
    await js(`history.back()`);
    await until(`location.pathname === '/groups/${open.id}' && !${ui('group-form')}`, 8000);
    await sleep(600);
    const placedOn = await js(`!!${ui('cover-crop-stage')} && ${ui('member-page')} === window.__page`);
    await key('Escape');
    const newerDrawn = await drawnAnew(6000);
    check(s, 'settings left while a cover is being placed leave its frame open, and the newer page is drawn after it', placedOn && newerDrawn, { placedOn, newerDrawn });
    // Reached by Back, too, its header takes what comes.
    await elsewhere(renamed);
    const afterBack = await called(renamed);
    check(s, 'and a group reached by Back is renamed in its header as well', afterBack);
    await elsewhere(open.display_name);
    await called(open.display_name);

    // Settings: a refused handle, then a change.
    await go(`/groups/${open.id}/edit`);
    // The layout's `groups.edit` form, as every edit is (docs/web-member-forms.md).
    await until(q('[data-ui="group-form"] [data-ui="layout-form"][data-form="groups.edit"] input[name="handle"]'), 8000);
    await typeInto('[data-ui="group-form"] input[name="handle"]', 'x');
    await clickOn('[data-ui="group-form"] [data-ui="form-submit"]');
    await until(`${q('[data-ui="form-field-handle"] [data-ui="field-error"]')}`, 6000);
    const refused = await js(`({ words: ${q('[data-ui="form-field-handle"] [data-ui="field-error"]')}.textContent, focus: document.activeElement?.name, invalid: ${q('input[name="handle"]')}.getAttribute('aria-invalid') })`);
    check(s, 'a handle una-rs refuses says why under it, in the catalog’s words, with focus there', refused.words === words['problem.invalid_handle'] && refused.focus === 'handle' && refused.invalid === 'true', refused);
    await js(`${q('input[name="handle"]')}.value = ''`);
    await js(`${q('[data-ui="form-field-join_policy"] [role="combobox"]')}.click()`);
    await until(q('[role="option"][data-value="approval"]'), 4000);
    await js(`${q('[role="option"][data-value="approval"]')}.click()`);
    await js(`(() => { const a = ${q('textarea[name="about"]')}; a.value = 'Readers who meet on Fridays.'; a.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    mark = sent.length;
    await clickOn('[data-ui="group-form"] [data-ui="form-submit"]');
    await until(`!${q('[data-ui="field-error"]')}`, 6000);
    let edited;
    for (let i = 0; i < 40; i++) {
        edited = await api('GET', `/groups/${open.id}`, undefined, owner.token);
        if (edited.join_policy === 'approval') break;
        await sleep(150);
    }
    const stayed = await js(`location.pathname`);
    check(s, 'Save stays in Settings', stayed === `/groups/${open.id}/edit`, stayed);
    check(s, 'Save sends what changed, and the group is as the form says', edited.join_policy === 'approval' && edited.about === 'Readers who meet on Fridays.' && edited.handle === null && asked(new RegExp(`/api/v1/groups/${open.id}$`), mark).filter((r) => r.method === 'PATCH').length === 1, { join: edited.join_policy, about: edited.about });
    // A second save compares with what the first saved: a handle alone, then taken away. una-rs has the change before the
    // form has its answer, and until then the button is busy and a press on it does nothing.
    const saved = () => until(`${q('[data-ui="group-form"] [data-ui="form-submit"]')}?.getAttribute('aria-busy') !== 'true'`, 8000);
    await saved();
    const patches = (from) => asked(new RegExp(`/api/v1/groups/${open.id}$`), from).filter((r) => r.method === 'PATCH');
    const groupNow = async (test) => {
        let g;
        for (let i = 0; i < 40; i++) {
            g = await api('GET', `/groups/${open.id}`, undefined, owner.token);
            if (test(g)) break;
            await sleep(150);
        }
        return g;
    };
    await typeInto('[data-ui="group-form"] input[name="handle"]', 'fridays');
    mark = sent.length;
    await clickOn('[data-ui="group-form"] [data-ui="form-submit"]');
    const named = await groupNow((g) => g.handle === 'fridays');
    const second = patches(mark).map((r) => r.body);
    await saved();
    check(s, 'a second save sends only what changed since the first', named.handle === 'fridays' && second.length === 1 && second[0] === '{"handle":"fridays"}', second);
    await js(`(() => { const h = ${q('[data-ui="group-form"] input[name="handle"]')}; h.value = ''; h.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    mark = sent.length;
    await clickOn('[data-ui="group-form"] [data-ui="form-submit"]');
    const unnamed = await groupNow((g) => g.handle === null);
    // A new picture still loading while the cover is taken off: what is shown last is both.
    await until(`!${ui('group-form')}?.querySelector('[data-ui="form-submit"][aria-busy="true"]')`, 8000);
    const face = await js(`${q(`${header} .page-head-lead img`)}?.getAttribute('src') ?? null`);
    const slow = await hold('GET', '*/api/v1/images/*size=medium*', 12000, { every: true });
    await give('[data-ui="profile-avatar-file"]', 'face.png', png(200, 200, [60, 60, 160]).toString('base64'));
    const loading = await slow.paused;
    await clickOn('[data-ui="profile-cover-remove"]');
    const off = await until(`!${ui('profile-cover-remove')}`, 6000);
    const faced = await until(`${ui('profile-avatar-pick')}.getAttribute('aria-disabled') !== 'true'`, 6000);
    await slow.release();
    await sleep(300);
    const both = { remove: await js(`!!${ui('profile-cover-remove')}`), cover: await coverPaths(), changed: (await js(`${q(`${header} .page-head-lead img`)}?.getAttribute('src') ?? null`)) !== face };
    check(s, 'a cover taken off while a new picture loads stays off once the picture is shown', loading && off && faced && !both.remove && both.cover === null && both.changed, { loading, off, faced, both });
    await api('PUT', `/profiles/${open.id}/cover`, { media_id: await pictured(640, 240) }, owner.token);
    check(s, 'clearing the handle takes it away', unnamed.handle === null && patches(mark).length === 1 && patches(mark)[0].body === '{"handle":null}', { handle: unnamed.handle, sent: patches(mark).map((r) => r.body) });
    // Opened by links, as the stream holds a page drawn once its link is up, and changed by another admin meanwhile: the stream says so, and the form stays with what is written in it.
    await go('/groups?q=circle');
    const card = `[data-ui="group-list"] .name[href="/groups/${unnamed.id}"]`;
    await until(q(card), 8000);
    await sleep(1500);
    await clickOn(card);
    await until(q('[data-ui="group-sections"] a[data-section="settings"]'), 8000);
    await clickOn('[data-ui="group-sections"] a[data-section="settings"]');
    await until(q('[data-ui="group-form"] input[name="handle"]'), 8000);
    const described = unnamed.about;
    await typeInto('[data-ui="group-form"] input[name="handle"]', 'halfwritten');
    await api('PATCH', `/groups/${unnamed.id}`, { about: 'From another admin.' }, owner.token);
    // Back to the tab: what it holds is checked, and the newer copy comes.
    await js(`document.dispatchEvent(new Event('visibilitychange'))`);
    const wentAway = await until(`${q('[data-ui="group-form"] input[name="handle"]')}?.value !== 'halfwritten'`, 3000);
    check(s, 'a group changed elsewhere while its settings are open leaves them open, with what was written in them', !wentAway, await js(`${q('[data-ui="group-form"] input[name="handle"]')}?.value ?? null`));
    await clickOn('[data-ui="group-sections"] a[data-section="about"]');
    const caughtUp = await until(`!${ui('group-form')} && document.querySelector('main').textContent.includes('From another admin.')`, 4000);
    check(s, 'and left, the page shows what came meanwhile, focus still in it', caughtUp && (await js(`!!document.activeElement?.closest('main')`)), { caughtUp, focus: await focused() });
    await api('PATCH', `/groups/${unnamed.id}`, { about: described ?? '' }, owner.token);
    // A page of other blocks that came meanwhile is drawn anew once the settings are left.
    await clickOn('[data-ui="group-sections"] a[data-section="settings"]');
    await until(q('[data-ui="group-form"] input[name="handle"]'), 8000);
    await pushPage(`/groups/${unnamed.id}`, 'timeline.post');
    const under2 = await drawnAnew(1500);
    await clickOn('[data-ui="group-sections"] a[data-section="about"]');
    const after2 = await drawnAnew(6000);
    check(s, 'a page of other blocks waits for the settings, and is drawn once they are left, focus still in it', !under2 && after2 && (await js(`!!document.activeElement?.closest('main')`)), { under: under2, after: after2, focus: await focused() });

    // A new group, then deleting it.
    // A new group is the layout's form page, as every other kind's is (docs/web-member-forms.md).
    await go('/groups/new');
    await until(q('[data-ui="layout-form"][data-form="groups.new"] [data-ui="form-submit"]'), 8000);
    const name = `Made here ${tag}`;
    await typeInto('[data-ui="layout-form"] input[name="display_name"]', name);
    await js(`${q('[data-ui="form-field-visibility"] [role="combobox"]')}.click()`);
    await until(q('[role="option"][data-value="closed"]'), 4000);
    await js(`${q('[role="option"][data-value="closed"]')}.click()`);
    // Its picture, and its cover, which is placed in its frame first.
    await give('[data-ui="form-media-input"][data-field="avatar_media_id"]', 'face.png', png(200, 200, [30, 90, 160]).toString('base64'));
    await until(`${q('[data-ui="form-field-avatar_media_id"] [data-ui="form-file"]')}?.dataset.state === 'ready'`, 10000);
    const uncropped = await js(`!${ui('cover-crop-stage')}`);
    await give('[data-ui="form-media-input"][data-field="cover_media_id"]', 'cover.png', newCover);
    await until(ui('cover-crop-stage'), 8000);
    await sleep(300);
    await clickOn('[data-ui="cover-crop-apply"]');
    await until(`${q('[data-ui="form-field-cover_media_id"] [data-ui="form-file"]')}?.dataset.state === 'ready' && !${ui('cover-crop-stage')}`, 10000);
    const button = await js(`${q('[data-ui="form-submit"]')}.textContent.trim()`);
    await clickOn('[data-ui="form-submit"]');
    await until(`/^\\/groups\\/\\d+$/.test(location.pathname) && ${q(header)}?.querySelector('h1')?.textContent === ${JSON.stringify(name)}`, 10000);
    const madeId = await js(`location.pathname.split('/')[2]`);
    const made = await api('GET', `/groups/${madeId}`, undefined, owner.token);
    check(s, "/groups/new is the layout's form, its button Create group; it makes a group with what the form says and opens it, its owner the member", button === 'Create group' && made.visibility === 'closed' && made.viewer?.role === 'owner' && (await js(`!!${q('[data-ui="group-sections"] a[data-section="settings"]')}`)), { button, visibility: made.visibility, role: made.viewer?.role });
    await until(`${q(`${header} > .page-cover img`)}`, 8000);
    const shownWith = await js(`({ cover: ${q(`${header} > .page-cover img`)}?.getAttribute('src').split('?')[0], face: ${q(`${header} .page-head-face img`)}?.getAttribute('src').split('?')[0]})`);
    check(s, 'and the picture and the cover chosen in the form are the new group’s', uncropped && !!made.avatar && !!made.cover && shownWith.cover === made.cover && shownWith.face === made.avatar, { uncropped, shownWith, avatar: made.avatar, cover: made.cover });
    await go(`/groups/${madeId}/edit`);
    await until(ui('group-delete'), 8000);
    await clickOn('[data-ui="group-delete"]');
    await until(ui('confirm-typed'), 6000);
    const before = await js(`${ui('confirm-ok')}.getAttribute('aria-disabled')`);
    await clickOn('[data-ui="confirm-ok"]');
    await sleep(300);
    const kept = (await fetch(`${t.API}/groups/${madeId}`, { headers: { authorization: `Bearer ${owner.token}` } })).status;
    await typeInto('[data-ui="confirm-typed"]', name.toLowerCase());
    await clickOn('[data-ui="confirm-ok"]');
    await until(`location.pathname === '/groups'`, 10000);
    const gone = (await fetch(`${t.API}/groups/${madeId}`, { headers: { authorization: `Bearer ${owner.token}` } })).status;
    check(s, "Delete group waits until the group's name is typed, then deletes it and goes to the list", before === 'true' && kept === 200 && gone === 404, { before, kept, gone });

    // Giving a group away.
    await go(`/groups/${inviting.id}/members`);
    await until(`${q(row)}`, 8000);
    await menu(row, 'make_owner');
    await until(ui('group-confirm'), 6000);
    await clickOn('[data-ui="confirm-ok"]');
    await until(`${q(`${row}[data-role="owner"]`)}`, 8000);
    const given = await api('GET', `/groups/${inviting.id}`, undefined, owner.token);
    check(s, 'Make owner asks, then gives the group away: the member is its owner and the giver an admin, here at once', given.viewer?.role === 'admin' && (await asJoiner(inviting.id)).viewer?.role === 'owner' && (await js(`!!${q('[data-ui="group-sections"] a[data-section="settings"]')}`)), given.viewer);
    await shot('group-members-1280-light');

    // Tabs for everyone (docs/list-navigation.md, "Tabs on a profile's page").
    const ADDED = '[data-ui="group-sections"] a[href*="/tabs/"]';
    const tabsOf = () => js(`[...document.querySelectorAll('[data-ui="group-sections"] a')].map((a) => a.textContent.trim() + (a.getAttribute('aria-current') ? '*' : ''))`);
    const addTab = async (name) => {
        await clickOn('[data-ui="profile-tab-add"]');
        await until(`${ui('profile-tab-name')} && ${ui('profile-tab-save')}`, 8000);
        await until(`document.activeElement?.dataset.ui === 'profile-tab-name'`, 3000);
        await typeText(name);
        await clickOn('[data-ui="profile-tab-save"]');
        await until(`!${ui('profile-tab-dialog')} && [...document.querySelectorAll('${ADDED}')].some((a) => a.textContent.trim() === ${JSON.stringify(name)} && a.getAttribute('aria-current'))`, 8000);
    };
    await go(`/groups/${open.id}`);
    await until(ui('profile-tab-add'), 8000);
    await addTab('Reading');
    await until(ui('profile-tab'), 8000);
    const addedAt = await js('location.pathname');
    const addedShows = await until(`${ui('profile-tab')}?.textContent.includes(${JSON.stringify(article.title)})`, 8000);
    check(
        s,
        "an admin adds a tab with +: it is last, opens at its address with the group's posts, takes focus and names the browser's tab",
        /^\/groups\/\d+\/tabs\/\d+$/.test(addedAt) && addedShows && (await tabsOf()).at(-1) === 'Reading*' && (await js(`document.activeElement?.textContent.trim()`)) === 'Reading' && (await js('document.title')).includes(fill('web.groups.title', { section: 'Reading', name: open.display_name })) && (await count('main h1')) === 1,
        { addedAt, addedShows, tabs: await tabsOf(), focus: await focused(), title: await js('document.title') },
    );
    await shot('group-tab-1280-light');
    await addTab('Second');
    await rightClick(`${ADDED}[aria-current]`);
    await until(`${q('[data-ui="context-menu"] [data-value="earlier"]')}`, 8000);
    const tabMenu = await js(`[...document.querySelectorAll('[data-ui="context-menu"] [role="menuitem"]')].map((e) => e.dataset.value)`);
    await clickOn('[data-ui="context-menu"] [data-value="earlier"]');
    await until(`document.querySelector('${ADDED}')?.textContent.trim() === 'Second'`, 8000);
    check(s, 'its menu edits it, moves it, copies its link and removes it; Move earlier puts it before the other, still open', tabMenu.join() === 'edit,earlier,copy,remove' && (await tabsOf()).slice(-2).join() === 'Second*,Reading', { tabMenu, tabs: await tabsOf() });
    await rightClick(`${ADDED}[aria-current]`);
    await until(`${q('[data-ui="context-menu"] [data-value="remove"]')}`, 8000);
    await clickOn('[data-ui="context-menu"] [data-value="remove"]');
    await until(ui('profile-tab-remove'), 6000);
    await clickOn('[data-ui="profile-tab-remove"]');
    await until(`location.pathname === '/groups/${open.id}' && document.querySelectorAll('${ADDED}').length === 1`, 8000);
    check(s, "Remove asks, takes it off and leaves its address for the group's page", (await tabsOf()).at(-1) === 'Reading' && (await js('location.pathname')) === `/groups/${open.id}`, { tabs: await tabsOf(), at: await js('location.pathname') });

    // A guest reads it as HTML, with one heading and the same tabs.
    const guestHtml = await (await fetch(new URL(addedAt, await js('location.origin')))).text();
    check(s, 'a guest gets the tab from una-rs as HTML: the header, the tab current, its posts, one heading', /<header class="page-head" data-ui="group-header"/.test(guestHtml) && /aria-current="page"[^>]*>.*?<span>Reading<\/span>/s.test(guestHtml) && guestHtml.includes(`/posts/${article.id}`) && guestHtml.match(/<h1/g)?.length === 1, guestHtml.match(/<header class="page-head".*?<\/header>/s)?.[0]?.slice(0, 400));

    // ---------- The member again: in by the link ----------
    await become(yuri, `/groups/${open.id}/join?token=${encodeURIComponent(token)}`);
    await until(ui('group-join-link-join'), 8000);
    check(s, "an invite link's address names the group and offers Join", (await textOf('[data-ui="group-join-link"] h1')) === open.display_name, await textOf('[data-ui="group-join-link"]'));
    await clickOn('[data-ui="group-join-link-join"]');
    await until(`location.pathname === '/groups/${open.id}' && ${q(`${header}[data-standing="member"]`)}`, 10000);
    check(s, 'Join by the link lets them in, though the group now asks for approval, and opens the group', (await asJoiner(open.id)).viewer?.status === 'active', (await asJoiner(open.id)).viewer);

    // The tab is theirs to read, not to change.
    await until(`${q(ADDED)}`, 8000);
    await rightClick(ADDED);
    await sleep(400);
    check(s, "a member sees the group's added tab, with no + and no menu to change it", (await tabsOf()).at(-1) === 'Reading' && !(await js(`!!${ui('profile-tab-add')}`)) && !(await js(`!!${q('[data-ui="context-menu"]')}`)), await tabsOf());
    const refusedTab = await fetch(new URL(`/api/v1/profiles/${open.id}/tabs`, await js('location.origin')), { method: 'POST', headers: { authorization: `Bearer ${joiner.token}`, 'content-type': 'application/json' }, body: JSON.stringify({ name: 'Mine', kind: 'posts.list' }) });
    check(s, 'and una-rs refuses one from them', refusedTab.status === 403, refusedTab.status);

    // A phone: the current tab, the last, is in view along the row.
    await viewport(390, 844);
    await go(addedAt);
    await until(ui('profile-tab'), 8000);
    await sleep(300);
    const inView = await js(`(() => { const a = ${q(`${ADDED}[aria-current]`)}.getBoundingClientRect(); return a.left >= 0 && a.right <= innerWidth; })()`);
    check(s, 'at 390 px an added tab is in view when it is the current one', inView, inView);
    await go(`/groups/${open.id}/members`);
    await until(`${q('[data-ui="group-member"]')}`, 8000);
    const fits = await js(`document.documentElement.scrollWidth <= document.documentElement.clientWidth`);
    check(s, "at 390 px a group's page fits, its sections scrolled sideways in their own row", fits, await js(`[document.documentElement.scrollWidth, document.documentElement.clientWidth]`));
    await shot('group-members-390-light');
    await viewport(1280, 800);

    // ---------- An owner whose account is suspended ----------
    await become(wanda, `/groups/${open.id}/members`);
    const theirRow = `[data-ui="group-member"]:not([data-role="owner"])`;
    await until(q(theirRow), 8000);
    const active = await entries(theirRow);
    // A group they aren't in, and their own page: what each offers before and while suspended.
    const another = await api('POST', '/groups', { display_name: `Another circle ${tag}` }, joiner.token);
    // And one they asked to join, which they may still take back.
    const askedFor = await api('POST', '/groups', { display_name: `Waiting circle ${tag}`, join_policy: 'approval' }, joiner.token);
    await api('POST', `/groups/${askedFor.id}/membership`, {}, owner.token);
    const ownPage = `/people/${(await api('GET', '/me', undefined, owner.token)).active_profile_id}`;
    const showing = async () => {
        await go(`/groups/${another.id}`);
        const drawn = await until(q(`${header} [data-ui="menu-trigger"]`), 8000);
        const join = await js(`!!${ui('group-join')}`);
        await go(ownPage);
        await until(ui('profile-edit'), 8000);
        return { drawn, join, tab: await js(`!!${ui('profile-tab-add')}`), edit: await js(`!!${ui('profile-edit')}`) };
    };
    const standing = await showing();
    stand(owner, 'suspended');
    try {
        const limited = await showing();
        check(s, 'someone suspended is offered no group to join and no tab to add to their page, which they may still open to clear', standing.join && standing.tab && standing.edit && limited.drawn && !limited.join && !limited.tab && limited.edit, { standing, limited });
        // The page they are left on is their own: its editor opens, with nothing new to choose for a picture.
        await js(`${ui('profile-edit')}.click()`);
        const editor = (await until(q('[data-ui="profile-editor"] textarea'), 8000)) && (await js(`${ui('profile-avatar-pick')}.getAttribute('aria-disabled') === 'true' && ${ui('profile-cover-pick')}.getAttribute('aria-disabled') === 'true'`));
        check(s, 'someone suspended opens the editor of their page and is offered no new picture or cover', editor, editor);
        await go('/groups');
        const row = `[...document.querySelectorAll('li')].find((li) => li.querySelector('a[href="/groups/${askedFor.id}"]'))`;
        const press = `${row}?.querySelector('[data-action="groups.join"]')`;
        const asked = (await until(`${press}?.dataset.state === 'requested'`, 8000)) && (await js(`(${press}.click(), true)`));
        const gone = asked && (await until(`${row} && !${press}`, 8000));
        await sleep(300);
        const left = await api('GET', `/groups/${askedFor.id}`, undefined, owner.token).then((g) => g.viewer?.status ?? null);
        check(s, 'a request to join taken back in the list while suspended leaves nothing to ask again', asked && gone && left === null && !(await js(`!!${press}`)), { asked, gone, left });
        await go(`/groups/${open.id}/members`);
        await until(q(theirRow), 8000);
        const offered = await entries(theirRow);
        const lists = await count('[data-ui="group-member-tabs"] a');
        await go(`/groups/${open.id}/edit`);
        await until(ui('group-delete'), 8000);
        const edit = await js(`({ delete: !!${ui('group-delete')}, form: !!${q('[data-ui="group-form"] form')}, error: !!${ui('group-form-error')} })`);
        const own = (list) => list.filter((v) => v.startsWith('make_') || v === 'remove' || v === 'ban').join();
        check(s, 'a suspended owner is offered to give the group away or delete it, and nothing else of running it', own(active).includes('remove') && own(offered) === 'make_owner' && lists === 0 && edit.delete && !edit.form && !edit.error, { active, offered, lists, edit });
        // Settings left open while it is lifted, and suspended again.
        const [formShown, deleteShown] = [q('[data-ui="group-form"] form'), ui('group-delete')];
        await js('window.__stayed = true');
        stand(owner, 'active');
        const lifted = (await until(`${formShown} && ${deleteShown}`, 10000)) && (await until(`!${q('[data-ui="group-form"] .layout-form-place')}`, 4000));
        stand(owner, 'suspended');
        const again = await until(`!${formShown} && ${deleteShown}`, 10000);
        const stayed = await js('window.__stayed === true');
        check(s, "an owner's open settings follow their standing: the form comes when a suspension is lifted and goes with the next, Delete staying", lifted && again && stayed, { lifted, again, stayed });
    } finally {
        stand(owner, 'active');
    }

    // One of their profiles suspended, and they act as another, which may upload: still nothing new for that one.
    const studio = await api('POST', '/profiles', { kind: 'organization', display_name: `Studio ${tag}` }, owner.token);
    const picks = async () => {
        await go(`/people/${studio.id}`);
        await until(ui('profile-edit'), 8000);
        await js(`${ui('profile-edit')}.click()`);
        await until(ui('profile-cover-pick'), 8000);
        return js(`['avatar', 'cover'].map((which) => document.querySelector('[data-ui="profile-' + which + '-pick"]')?.getAttribute('aria-disabled') ?? 'offered').join()`);
    };
    const free = await picks();
    standProfile(studio.id, 'suspended');
    const held = await picks();
    check(s, 'a suspended profile is offered no new picture or cover by its owner acting as another', free === 'offered,offered' && held === 'true,true', { free, held });

    // Back to the session the scenario found.
    await become(found, '/');
}
