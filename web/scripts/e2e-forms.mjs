// The member pages that hold a form una-rs describes (`layout.form`: /posts/new, /events/new, /discussions/new…),
// drawn by web/src/forms/form.tsx; run by scripts/e2e.mjs with its tools (`t`), and alone with `E2E_ONLY=forms`.
// A guest is refused the page and the write, and has no Create button; a member starts a discussion from its section
// header's action, is shown what an empty form lacks, writes a post at 1280 px, edits it from its ⋯ menu, finds every
// kind behind the sidebar's Create button, writes in a group from its Content tab, opens the feed's post box from
// the add menu's Update, and creates an event at 375 px from its header, its cover placed in a 16:9 frame first, each
// opening the item made.
//
// No accounts of its own: the run's writer (Wanda) signs in once, and the session the scenario found is put back
// at the end.

import { png } from './e2e-member.mjs';

export async function formChecks(t) {
    const { API, api, go, js, until, key, sleep, typeText, clickOn, check, ui, send, signInAs, clearSession, viewport, sent, tag, writer, words } = t;
    const s = 'forms';
    const q = (selector) => `document.querySelector(${JSON.stringify(selector)})`;
    const ready = (name) => q(`[data-ui="layout-form"][data-form="${name}"] [data-ui="form-submit"]`);
    const typeInto = async (selector, text) => {
        await js(`${q(selector)}.focus()`);
        await typeText(text);
    };
    /** A field the browser draws its own picker for (a date and time): set as the picker would. */
    const setValue = (selector, value) => js(`(() => { const e = ${q(selector)}; e.value = ${JSON.stringify(value)}; e.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    const madeAt = async (base) => {
        const ok = await until(`/^\\/${base}\\/\\d+$/.test(location.pathname) && !${ui('layout-form')}`, 10000);
        return ok ? (await js('location.pathname')).split('/').pop() : null;
    };
    const posted = (path, from) => sent.slice(from).filter((r) => r.method === 'POST' && new URL(r.url).pathname === `/api/v1${path}`);
    const cookies = async () =>
        (await send('Network.getAllCookies')).result.cookies.map((c) => ({ name: c.name, value: c.value, domain: c.domain, path: c.path, secure: c.secure, httpOnly: c.httpOnly, ...(c.sameSite ? { sameSite: c.sameSite } : {}), ...(c.session ? {} : { expires: c.expires }) }));
    const found = await cookies();

    // ---------- A guest ----------
    await clearSession();
    await viewport(1280, 800);
    await go('/posts/new');
    await until(ui('not-found'), 8000);
    check(s, 'a guest at /posts/new is shown no form: the page is for members', (await js(`!!${ui('not-found')}`)) && !(await js(`!!${ui('layout-form')}`)), await js(`document.querySelector('h1')?.textContent`));
    const refused = await fetch(`${API}/posts`, { method: 'POST', headers: { 'content-type': 'application/json', accept: 'application/json' }, body: JSON.stringify({ title: `A guest's post ${tag}`, body_html: '<p>Hello</p>' }) });
    check(s, "and una-rs refuses a guest's post", refused.status === 401, refused.status);
    check(s, 'a guest has no Create button', !(await js(`!!document.querySelector('.rail-create')`)));

    // ---------- The section header's action ----------
    await signInAs(writer);
    await go('/discussions');
    const action = '[data-ui="page-header-action"][href="/discussions/new"]';
    await until(q(action), 8000);
    await clickOn(action);
    const opened = await until(`location.pathname === '/discussions/new' && ${ready('discussions.new')}`, 10000);
    const heading = await js(`document.querySelector('[data-ui="layout-form"] h1')?.textContent.trim() ?? null`);
    check(s, "the Discussions header's action opens /discussions/new, its form under one heading", opened && !!heading && (await js(`document.querySelectorAll('main h1').length`)) === 1, heading);

    // What an empty form lacks, said where it is, and the first of it focused.
    let mark = sent.length;
    await clickOn('[data-ui="form-submit"]');
    const titleWrong = `${q('[data-ui="layout-form"] input[name="title"]')}?.getAttribute('aria-invalid') === 'true'`;
    const shown = await until(`${titleWrong} && ${q('[data-ui="field-error"][data-field="body_html"]')}`, 8000);
    const focus = await js(`document.activeElement?.getAttribute('name')`);
    check(s, 'an empty form is answered field by field (422), and the title takes focus', shown && focus === 'title' && posted('/discussions', mark).length === 1 && (await js('location.pathname')) === '/discussions/new', { focus, sent: posted('/discussions', mark).length });

    const topic = `Where do we meet ${tag}`;
    await typeInto('[data-ui="layout-form"] input[name="title"]', topic);
    const cleared = await until(`!(${titleWrong})`, 3000);
    await typeInto('[data-ui="layout-form"] [data-ui="editor-text"]', 'Friday or Saturday?');
    await clickOn('[data-ui="form-submit"]');
    const discussion = await madeAt('discussions');
    const made = discussion ? await api('GET', `/discussions/${discussion}`, undefined, writer.token) : null;
    check(s, "its error goes as the title is written; the discussion is made and opened", cleared && made?.title === topic && /Friday or Saturday\?/.test(made?.body_html ?? ''), { discussion, title: made?.title });

    // ---------- A post, from the Posts header's action ----------
    await go('/posts');
    const postAction = '[data-ui="page-header-action"][href="/posts/new"]';
    await until(q(postAction), 8000);
    await clickOn(postAction);
    const write = await until(`location.pathname === '/posts/new' && ${ready('posts.new')}`, 10000);
    check(s, "the Posts header's action opens /posts/new with the post's form", write, await js('location.pathname'));
    const title = `Notes from the meeting ${tag}`;
    await typeInto('[data-ui="layout-form"] input[name="title"]', title);
    await typeInto('[data-ui="layout-form"] textarea[name="summary"]', 'What we agreed.');
    await typeInto('[data-ui="layout-form"] [data-ui="editor-text"]', 'We meet on Fridays.');
    mark = sent.length;
    await clickOn('[data-ui="form-submit"]');
    const post = await madeAt('posts');
    const p = post ? await api('GET', `/posts/${post}`, undefined, writer.token) : null;
    check(s, 'the post is published once and opened, with its title, summary and text', p?.title === title && p?.summary === 'What we agreed.' && /We meet on Fridays\./.test(p?.body_html ?? '') && posted('/posts', mark).length === 1, { post, title: p?.title, sent: posted('/posts', mark).length });

    // ---------- Editing it, from its ⋯ menu ----------
    await go(`/posts/${post}`);
    const more = '[data-ui="item-actions"] [data-ui="menu-trigger"]';
    await until(q(more), 8000);
    await clickOn(more);
    const editItem = '[data-ui="menu-item"][data-value="edit"]';
    await until(q(editItem), 5000);
    await clickOn(editItem);
    const editing = await until(`location.pathname === '/posts/${post}/edit' && ${ready('posts.edit')}`, 10000);
    const kept = await js(`${q('[data-ui="layout-form"] input[name="title"]')}?.value ?? null`);
    check(s, "the post's ⋯ menu has Edit, which opens its edit page with what it says", editing && kept === title, { at: await js('location.pathname'), kept });
    const renamed = `${title} (edited)`;
    await setValue('[data-ui="layout-form"] input[name="title"]', renamed);
    await clickOn('[data-ui="form-submit"]');
    const saved = await until(`location.pathname === '/posts/${post}'`, 10000);
    const p2 = await api('GET', `/posts/${post}`, undefined, writer.token);
    check(s, 'saving the edit changes the title and opens the post', saved && p2?.title === renamed, { title: p2?.title });

    // ---------- The sidebar's Create button ----------
    await go('/posts');
    const create = '.rail-create';
    const hasCreate = await until(q(create), 8000);
    await clickOn(create);
    await until(q('[data-ui="menu"] [data-ui="menu-item"][data-value="/events/new"]'), 8000);
    const kinds = await js(`[...document.querySelectorAll('[data-ui="menu"] [data-ui="menu-item"]')].map((e) => e.dataset.value)`);
    const every = ['/posts/new', '/groups/new', '/discussions/new', '/feed#compose', '/photos/new', '/videos/new', '/files/new', '/albums/new', '/events/new'].every((k) => kinds?.includes(k));
    check(s, "the sidebar's Create button opens a menu of every kind a member can make", hasCreate && every, kinds);
    await clickOn('[data-ui="menu"] [data-ui="menu-item"][data-value="/discussions/new"]');
    check(s, "and its Discussion opens the discussion's form", await until(`location.pathname === '/discussions/new' && ${ready('discussions.new')}`, 10000), await js('location.pathname'));

    // ---------- In a group, from its Content tab ----------
    const group = await api('POST', '/groups', { display_name: `Forms group ${tag}` }, writer.token);
    await go(`/groups/${group?.id}/content`);
    const addInGroup = '[data-ui="group-content-add"][data-kind="posts"]';
    await until(q(addInGroup), 10000);
    await clickOn(addInGroup);
    const inGroup = await until(`location.pathname === '/posts/new' && ${ready('posts.new')}`, 10000);
    // The group is chosen once the form's choices of where to post have come, a moment after the form shows.
    await until(`${q('[data-ui="layout-form"] [name="context_id"]')}?.value === ${JSON.stringify(group?.id ?? '')}`, 8000);
    const preset = await js(`${q('[data-ui="layout-form"] [name="context_id"]')}?.value ?? null`);
    check(s, "a group's Content tab opens the post form with the group chosen", inGroup && !!group?.id && preset === group.id, { group: group?.id, preset });

    // ---------- The add menu's Update: the feed's post box ----------
    await go('/feed#compose');
    const composing = await until(`location.pathname === '/feed' && location.hash === '' && !!document.activeElement?.closest('[data-ui="composer"]')`, 10000);
    check(s, "/feed#compose opens the feed's post box with focus in it, and takes the hash off", composing, await js('location.href'));

    // ---------- An event, on a phone ----------
    await viewport(375, 812);
    await go('/events');
    const eventAction = '[data-ui="page-header-action"][href="/events/new"]';
    await until(q(eventAction), 8000);
    await clickOn(eventAction);
    await until(`location.pathname === '/events/new' && ${ready('events.new')}`, 10000);
    const wide = await js(`document.documentElement.scrollWidth > innerWidth`);
    const zone = await js('Intl.DateTimeFormat().resolvedOptions().timeZone');
    const startZone = await js(`${q('[data-ui="layout-form"] input[name="timezone"]')}?.value ?? null`);
    check(s, "at 375 px the Events header's action opens /events/new, which fits the screen, its time zone the browser's", !wide && startZone === zone, { wide, startZone, zone });
    const name = `Friday meeting ${tag}`;
    await typeInto('[data-ui="layout-form"] input[name="title"]', name);
    await setValue('[data-ui="layout-form"] input[name="starts_at"]', '2027-03-05T18:30');
    await typeInto('[data-ui="layout-form"] input[name="location"]', 'The library');
    // Its cover, a tall picture, is placed in a 16:9 frame before it goes up; giving up another keeps the one there is.
    const chooseCover = async (name) => {
        await js(`(() => { const b = atob('${png(600, 900, [40, 120, 90]).toString('base64')}'); const a = new Uint8Array(b.length); for (let i = 0; i < b.length; i++) a[i] = b.charCodeAt(i);
            const dt = new DataTransfer(); dt.items.add(new File([a], ${JSON.stringify(name)}, { type: 'image/png' }));
            const input = ${q('[data-ui="form-media-input"][data-field="cover_media_id"]')}; input.files = dt.files; input.dispatchEvent(new Event('change', { bubbles: true })); })()`);
        await until(ui('cover-crop-stage'), 8000);
        await sleep(400);
    };
    const uploads = (from) => posted('/uploads', from).length;
    const listed = () => js(`[...document.querySelectorAll('[data-ui="form-field-cover_media_id"] .composer-file-title')].map((e) => e.textContent)`);
    /** The dialog at a size: inside the window, scrolling neither way, its frame 16:9. */
    const fits = () => js(`(() => { const d = document.querySelector('.ui-dialog.cover-crop'), r = d.getBoundingClientRect(), f = ${ui('cover-crop-stage')}.getBoundingClientRect(), b = ${ui('cover-crop-apply')}.getBoundingClientRect();
        return r.left >= 0 && r.top >= 0 && r.right <= innerWidth && r.bottom <= innerHeight && d.scrollWidth <= d.clientWidth && b.bottom <= r.bottom && Math.abs(f.width / f.height - 16 / 9) < 0.03; })()`);
    let from = sent.length;
    await chooseCover('first.png');
    const phone = await fits();
    await viewport(320, 568);
    await sleep(200);
    const small = await fits();
    await viewport(375, 812);
    const before = uploads(from);
    await clickOn('[data-ui="cover-crop-apply"]');
    await until(`${q('[data-ui="form-field-cover_media_id"] [data-ui="form-file"]')}?.dataset.state === 'ready' && !${ui('cover-crop-stage')}`, 10000);
    const applied = { sent: uploads(from), files: await listed() };
    from = sent.length;
    await chooseCover('second.png');
    await key('Escape');
    await until(`!${ui('cover-crop-stage')}`, 4000);
    const after = { sent: uploads(from), files: await listed(), focus: await js(`document.activeElement?.dataset.field`) };
    check(s, "a form's cover is placed in its 16:9 frame, which fits a 375 and a 320 px screen, before it is uploaded", phone && small && before === 0 && applied.sent === 1 && applied.files.join() === 'first.webp', { phone, small, before, applied });
    check(s, 'and another one given up leaves the one there was', after.sent === 0 && after.files.join() === 'first.webp' && after.focus === 'cover_media_id', after);
    mark = sent.length;
    await clickOn('[data-ui="form-submit"]');
    const event = await madeAt('events');
    const e = event ? await api('GET', `/events/${event}`, undefined, writer.token) : null;
    const expected = await js(`new Date('2027-03-05T18:30').toISOString()`);
    const shape = e?.cover ? await js(`(async () => { const i = new Image(); i.src = ${JSON.stringify(e.cover.url)}; await i.decode(); return [i.naturalWidth, i.naturalHeight]; })()`) : null;
    check(s, "and the event has it, the part that was in the frame", shape?.[0] === 600 && shape?.[1] === 338, { shape, cover: e?.cover });
    check(s, 'the event is made at the time written, in that zone, and opened', e?.title === name && Date.parse(e?.starts_at) === Date.parse(expected) && e?.timezone === zone && e?.location === 'The library' && posted('/events', mark).length === 1, { event, starts_at: e?.starts_at, expected, timezone: e?.timezone });

    // ---------- Inviting friends, from the account menu's page ----------
    await go('/invite');
    await until(ready('invites.invite'), 10000);
    const invites = await js(`({ heading: document.querySelector('main h1')?.textContent.trim(), elsewhere: !!${ui('not-here-yet')}, label: document.querySelector('[data-ui="layout-form"] input[name="email"]')?.labels?.[0]?.textContent.trim() })`);
    check(s, 'Invite friends is a page of the app, its form under its name', invites.heading === words['page.invite'] && !invites.elsewhere && invites.label === words['form.invites.invite.email'], invites);
    await js('window.__vts && (window.__vts.length = 0)');
    await clickOn('[data-ui="form-submit"]');
    await until(ui('invite-link'), 8000);
    await sleep(300);
    const link = await js(`({ value: ${ui('invite-link')}?.value, readOnly: ${ui('invite-link')}?.readOnly, focus: document.activeElement?.dataset.ui, copy: !!${ui('invite-link-copy')} })`);
    check(s, 'sent with no address, it shows the link that was made, focused, with a Copy button', /\/register\?invite=[\w.~-]+$/.test(link.value ?? '') && link.readOnly && link.focus === 'invite-link' && link.copy, link);
    await js(`navigator.clipboard.writeText = async (x) => { window.__copied = x; }`);
    await clickOn('[data-ui="invite-link-copy"]');
    await until(`${ui('invite-link-said')}?.textContent.trim()`, 4000);
    check(s, 'Copy copies it and says so', (await js('window.__copied')) === link.value && (await js(`${ui('invite-link-said')}.textContent.trim()`)) === words['web.groups.copied'], await js('window.__copied'));
    await clickOn('[data-ui="invite-another"]');
    await until(ready('invites.invite'), 8000);
    const friend = `web-e2e-friend-${tag}@example.test`;
    const again = await js(`document.activeElement?.getAttribute('name')`);
    await typeInto('[data-ui="layout-form"] input[name="email"]', friend);
    await clickOn('[data-ui="form-submit"]');
    await until(`${ui('invite-made')}?.textContent.includes(${JSON.stringify(friend)})`, 8000);
    const mine = (await api('GET', '/invites', undefined, writer.token)).items;
    check(s, 'Invite someone else brings the form back; with an address it says whom it was mailed to', again === 'email' && mine.length === 2 && mine[0].email === friend, { again, mine });

    // The pages open to everyone are a member's too.
    await go('/request-invite');
    const asks = await until(ui('request-invite-form'), 8000);
    await go('/unsubscribe');
    const bare = await until(`${ui('unsubscribe')}?.dataset.step === 'no-token'`, 8000);
    check(s, "asking for an invitation and an email's unsubscribe link are pages of the app for a member too", asks && bare && !(await js(`!!${ui('not-here-yet')}`)), { asks, bare });

    // The link that was made, opened by the friend.
    await clearSession();
    await go(new URL(link.value).pathname + new URL(link.value).search);
    const invitation = await until(`location.pathname === '/sign-up' && location.search === ${JSON.stringify(new URL(link.value ?? 'http://x/').search)} && ${ui('sign-up-form')}`, 8000);
    check(s, 'an invitation\'s link opens the sign-up form with the invitation kept', invitation, await js('location.href'));

    // ---------- Back to the session the scenario found ----------
    await viewport(1280, 800);
    await send('Network.clearBrowserCookies');
    if (found.length) await send('Network.setCookies', { cookies: found });
}
