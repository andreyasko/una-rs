// Stages 4k's and 4l's browser checks (docs/web-member-settings.md, "Checks"), run by scripts/e2e.mjs with its tools
// (`t`); `E2E_ONLY=settings` runs them alone. In the whole run they come last, since they end sessions, change how
// accounts sign in and delete one:
//
// - the member (Mira): the list and the pane at 1280 and 390, Back between sections, the checkup against what /me
//   says, Account's language and theme, Notifications in its new place, Switch, right to left and dark; Privacy's two
//   audiences and a field's (one the owner lets her choose), read back through the API, and the default audience for
//   new posts the composer starts from; Blocked and muted: Yuri blocked and muted from his profile and hidden from
//   People, each undone on the page and done again with Undo; Your profiles: an organization made from the form,
//   acted as (the group's heading follows), deleted after the row's question and the confirmation;
// - the editor (Eda): linking the stand-in, the callback's `linked` landing on Security; then a link to a person
//   whose address differs, with the vouch warning, and the checkup counting it (two-factor is on);
// - the page editor (Pia): the dialog's password path with the code, its remaining time, new recovery codes (shown
//   once, downloaded), two-factor off and set up again from the QR code, the person Eda linked refused
//   (`external_identity_taken`), a session signed out from the list, the password changed (her other sessions
//   refused);
// - the passwordless account (Ana, two-factor on): the dialog offers the stand-in and no password, the window opens,
//   comes back, closes and the waiting write goes once; Remove on her only link refused with its reason; a blocked
//   window falls back to this tab; a first password, after which Remove is allowed;
// - the provider account with an unconfirmed address (Bea): the checkup's Resend; confirmed, the dialog's
//   "Email me a link", the code from the mail (read from the server's log), and its link opened in another tab;
// - Your data, last: the owner (Ada, in the session the run brings here) told what may keep the account before the
//   button, and refused as the site's last administrator, nothing deleted; then Bea's last profile not offered for
//   deletion, and her account deleted with what she wrote, confirmed through the stand-in, the app signed out.
//
// No account of its own (the run is at ten sign-ups an hour). Sign-ins: Mira, Eda and Pia once each by password
// (Pia once more through the API, for a session the password change ends), the provider accounts through the
// stand-in, which counts nothing; the owner by the cookies of the session the run is in.

import { readFileSync } from 'node:fs';

export async function settingsChecks(t) {
    const { API, api, go, js, until, key, typeText, clickOn, pick, check, ui, send, sleep, viewport, media, sent, words, focused, shot, signInAs, clearSession, nextCode, base32, verifyEmail, idp, PROVIDER, alone, BASE, member, pager, editor, people, tag, other, admin, confirmed } = t;
    const s = 'settings';
    const q = (selector) => `document.querySelector(${JSON.stringify(selector)})`;
    const textOf = (selector) => js(`${q(selector)}?.textContent.trim() ?? null`);
    const count = (selector) => js(`document.querySelectorAll(${JSON.stringify(selector)}).length`);
    const fill = (k, args = {}) => words[k].replace(/\{(\w+)\}/g, (_, a) => args[a] ?? `{${a}}`);
    const where = () => js('location.pathname');
    const button = `[data-ui="provider"][data-provider="${PROVIDER}"]`;
    const dialogOpen = () => until(`${ui('prompt')} && document.querySelector('[role=dialog]')`, 8000);
    const dialogGone = () => until(`!document.querySelector('[role=dialog]')`, 15000);
    /** A status of a token: 200 while its session lives, 401 once it ended. */
    /** /me as this browser's session has it. */
    const pageMe = () => js(`fetch('/api/v1/me', { headers: { accept: 'application/json' } }).then((r) => r.json())`);
    const tokenStatus = async (token) => (await fetch(`${API}/me`, { headers: { authorization: `Bearer ${token}`, accept: 'application/json' } })).status;
    /** Into the focused field: select what's there, then type. */
    const typeInto = async (selector, text) => {
        await js(`(() => { const i = ${q(selector)}; i.focus(); i.select?.(); })()`);
        await typeText(text);
    };
    /** Signs in through the stand-in as `person` in this browser, with `account`'s code when it has two-factor on. */
    const throughProvider = async (person, account) => {
        await clearSession();
        await go('/sign-in');
        await js(`sessionStorage.clear()`);
        idp.person = person;
        await until(q(button), 8000);
        await clickOn(button);
        if (account?.secret) {
            if (!(await until(`document.querySelector('[data-ui="external"] input[name=code]')`, 15000))) throw new Error('no code step: ' + (await js(`document.body.innerText.slice(0, 300)`)));
            await typeInto('[data-ui="external"] input[name=code]', await nextCode(account));
            await key('Enter');
        }
        if (!(await until(`${ui('member-home')}`, 15000))) throw new Error('the provider did not sign in: ' + (await js(`document.body.innerText.slice(0, 300)`)));
    };
    /** The newest confirmation mail to `email` in the server's log: its code and its link's token. */
    const mailed = async (email, after) => {
        const file = process.env.E2E_SERVER_LOG;
        if (!file) return null;
        for (let i = 0; i < 100; i++) {
            const lines = readFileSync(file, 'utf8')
                .replace(/\u001b\[[0-9;]*m/g, '')
                .split('\n')
                .filter((l) => l.includes('email not sent') && l.includes(email) && l.includes('/confirm?token='));
            if (lines.length > after) {
                const line = lines[lines.length - 1];
                // The body is quoted with its line breaks as `\n`: the code stands between them.
                const code = /(?:^|[^0-9A-Z])([0-9A-HJKMNP-TV-Z]{4}-[0-9A-HJKMNP-TV-Z]{4})(?![0-9A-Z])/.exec(line)?.[1];
                const token = /\/confirm\?token=([A-Za-z0-9_.~-]+)/.exec(line)?.[1];
                return { code, token, count: lines.length };
            }
            await sleep(100);
        }
        return null;
    };
    const mailCount = (email) => {
        const file = process.env.E2E_SERVER_LOG;
        if (!file) return 0;
        return readFileSync(file, 'utf8')
            .split('\n')
            .filter((l) => l.includes('email not sent') && l.includes(email) && l.includes('/confirm?token=')).length;
    };
    /** Records the windows the page opens, and whether each was closed. */
    const watchWindows = () => js(`(() => { if (window.__wins) return; window.__wins = []; const o = window.open; window.open = function (...a) { const w = o.apply(window, a); window.__wins.push(w); return w; }; })()`);
    await send('Browser.setDownloadBehavior', { behavior: 'deny' }).catch(() => {});
    // The owner's session, which the whole run is in when it comes here (another's, or none, in a shard): kept for Your data.
    const jar = (await send('Network.getAllCookies')).result.cookies.map((c) => ({ name: c.name, value: c.value, domain: c.domain, path: c.path, secure: c.secure, httpOnly: c.httpOnly, ...(c.sameSite ? { sameSite: c.sameSite } : {}), ...(c.session ? {} : { expires: c.expires }) }));
    const whoFirst = await js(`fetch('/api/v1/me', { headers: { accept: 'application/json' } }).then((r) => (r.ok ? r.json() : null)).then((m) => m?.account.email ?? null)`).catch(() => null);
    const ownerJar = whoFirst === admin.email ? jar : [];
    await viewport(1280, 800);
    await media();

    // ---------- The member: the screen at both widths ----------
    await clearSession();
    await signInAs(member);
    const mira = await api('GET', '/me', undefined, member.token);
    await go('/settings');
    await until(`${ui('settings')} && ${ui('checkup')}`, 10000);
    const index = await js(`({
        sections: [...document.querySelectorAll('[data-ui="settings-section"]')].map((a) => a.dataset.section),
        current: document.querySelector('[data-ui="settings-section"][aria-current]')?.dataset.section ?? null,
        h1: document.querySelector('main h1')?.textContent, title: document.title,
        whose: ${ui('settings-whose')}?.textContent, switcher: !!${ui('settings-switch')},
        side: (() => { const l = ${ui('settings-list')}.getBoundingClientRect(); const p = document.querySelector('.settings-pane').getBoundingClientRect(); return l.right <= p.left + 1; })(),
        fine: !!${ui('checkup-fine')}, resolves: ${JSON.stringify(sent.length)} })`);
    const active = mira.profiles.find((p) => p.id === mira.active_profile_id);
    // Payments' section is there for who has orders (scripts/e2e-payments.mjs ran before, and Mira bought).
    const bought = (await api('GET', '/payments/standing', undefined, member.token)).has_orders ? ['payments'] : [];
    check(s, 'at 1280 /settings is the list beside the checkup: the account’s sections, then the acting profile’s under its name, with Switch', JSON.stringify(index.sections) === JSON.stringify(['account', 'security', 'profiles', 'data', ...bought, 'privacy', 'notifications', 'blocked']) && index.current === null && index.side && index.h1 === words['web.settings.title'] && index.title.includes(`${words['web.settings.title']} · `) && index.whose === active.display_name && index.switcher === mira.profiles.length > 1, index);
    check(s, "the checkup says what /me says: Mira's address is confirmed, her account has a password, so nothing needs her attention", mira.account.email_verified && index.fine && (await count('[data-ui="checkup-item"]')) === 0, { verified: mira.account.email_verified, fine: index.fine });
    const resolved = sent.filter((r) => r.url.includes('/layout/resolve?platform=web&path=%2Fsettings')).length;
    check(s, "settings are the app's own screen: the layout's page at /settings isn't asked for", resolved === 0, resolved);

    // A section by its link: the address, the list's mark, the heading focused and the title.
    await clickOn('[data-ui="settings-section"][data-section="account"]');
    await until(`location.pathname === '/settings/account' && ${ui('settings-email-address')}`, 10000);
    const opened = await js(`({ current: document.querySelector('[data-ui="settings-section"][aria-current="page"]')?.dataset.section, h1: document.querySelector('main h1')?.textContent, focus: document.activeElement?.tagName, title: document.title, email: ${ui('settings-email-address')}.textContent, state: ${ui('settings-email-state')}.textContent, listShown: getComputedStyle(${ui('settings-list')}).display !== 'none', back: getComputedStyle(${ui('settings-back')}).display })`);
    check(s, 'a section is a link: its address, aria-current in the list, its heading focused and in the title; the list stays beside it', opened.current === 'account' && opened.h1 === words['web.settings.section.account'] && opened.focus === 'H1' && opened.title.includes(`${words['web.settings.section.account']} · `) && opened.listShown && opened.back === 'none', opened);
    check(s, 'Account: the address and whether it is confirmed', opened.email === member.email && opened.state === words['web.settings.email.confirmed'], opened);
    await js('history.back()');
    const backed = await until(`location.pathname === '/settings' && ${ui('checkup')}`, 8000);
    await js('history.forward()');
    const forward = await until(`location.pathname === '/settings/account' && ${ui('settings-email-address')}`, 8000);
    check(s, 'Back and Forward move between the checkup and a section', backed && forward, await where());

    // Language and theme, saved as they change.
    await pick('[data-ui="settings-language"]', 'ru');
    const ru = await until(`document.documentElement.lang === 'ru'`, 8000);
    const locale = (await api('GET', '/me', undefined, member.token)).account.locale;
    check(s, "Account's language is the account's: the page in Russian, /me's locale ru", ru && locale === 'ru' && (await js(`document.querySelector('main h1').textContent`)) === 'Аккаунт', { ru, locale });
    await pick('[data-ui="settings-language"]', 'en');
    await until(`document.documentElement.lang === 'en'`, 8000);
    await clickOn('[data-ui="settings-theme"][value="dark"]');
    const dark = await js(`[document.documentElement.dataset.theme, localStorage.getItem('una.theme')]`);
    await clickOn('[data-ui="settings-theme"][value="system"]');
    const system = await js(`[document.documentElement.dataset.theme ?? null, localStorage.getItem('una.theme')]`);
    check(s, 'Appearance is for this browser: Dark sets it, System takes it away', dark[0] === 'dark' && dark[1] === 'dark' && system[0] === null && system[1] === null, { dark, system });
    // The same three switches as the footer's and the account menu's.
    await until(ui('access-motion'), 5000);
    const access = () => js(`['contrast', 'motion', 'density'].map((n) => document.querySelector('[data-ui="access-' + n + '"][role="switch"]')?.checked)`);
    const atFirst = await access();
    await clickOn('[data-ui="access-motion"]');
    const turned = { switches: await access(), motion: await js(`document.documentElement.dataset.motion`) };
    await clickOn('[data-ui="access-motion"]');
    const turnedBack = { switches: await access(), motion: await js(`document.documentElement.dataset.motion`) };
    await js(`localStorage.removeItem('una.motion')`);
    check(s, 'Increase contrast, Reduce motion and Compact mode are switches there too', atFirst.join() === 'false,false,false' && turned.switches[1] && turned.motion === 'reduce' && !turnedBack.switches[1] && turnedBack.motion === 'full', { atFirst, turned, turnedBack });

    // Notifications in its new place.
    await clickOn('[data-ui="settings-section"][data-section="notifications"]');
    const notes = await until(`location.pathname === '/settings/notifications' && document.querySelector('[data-ui="settings"] [data-ui="notification-settings"]') && document.querySelectorAll('[data-ui="notification-switch"]').length > 0`, 10000);
    check(s, 'Notifications is a section of settings now, its heading the section’s', notes && (await js(`document.querySelector('main h1').textContent`)) === words['web.settings.section.notifications'], await js(`document.querySelector('main h1')?.textContent`));

    // Switch: the group's heading follows the profile acting.
    if (mira.profiles.length > 1) {
        const other = mira.profiles.find((p) => p.id !== mira.active_profile_id);
        await clickOn('[data-ui="settings-switch"]');
        await until(`document.querySelector('[data-ui="settings-switch-to"][data-profile="${other.id}"]')`, 4000);
        await clickOn(`[data-ui="settings-switch-to"][data-profile="${other.id}"]`);
        const switched = await until(`${ui('settings-whose')}?.textContent === ${JSON.stringify(other.display_name)}`, 8000);
        const nowActing = (await api('GET', '/me', undefined, member.token)).active_profile_id;
        check(s, "Switch acts as another profile in this session: the profile group's heading names it", switched && nowActing === mira.active_profile_id, { heading: await textOf('[data-ui="settings-whose"]'), nodeSession: nowActing });
        await clickOn('[data-ui="settings-switch"]');
        await until(`document.querySelector('[data-ui="settings-switch-to"][data-profile="${mira.active_profile_id}"]')`, 4000);
        await clickOn(`[data-ui="settings-switch-to"][data-profile="${mira.active_profile_id}"]`);
        await until(`${ui('settings-whose')}?.textContent === ${JSON.stringify(active.display_name)}`, 8000);
    }


    // ---------- The member: privacy, the composer's default, the three lists, her profiles (stage 4l) ----------
    const miraId = mira.active_profile_id;
    const yuriId = (await api('GET', '/me', undefined, other.token)).active_profile_id;
    const editable = () => api('GET', `/profiles/${miraId}/editable`, undefined, member.token);
    /** Waits for una-rs to say `ok` of what `read` reads. */
    const settled = async (read, ok, ms = 8000) => {
        for (const t0 = Date.now(); Date.now() - t0 < ms; await sleep(150)) if (ok(await read())) return true;
        return false;
    };
    // A field whose value's audience its owner may choose: the owner lets them choose for one, and Mira gives it a value.
    await confirmed(admin);
    const personFields = (await api('GET', '/admin/fields?form=person', undefined, admin.token)).fields;
    const choosable = personFields.find((f) => f.type === 'date' && f.displays.includes('edit')) ?? null;
    if (choosable) {
        await api('PATCH', `/admin/fields/${choosable.id}`, { audience_choosable: true }, admin.token);
        await api('PATCH', `/profiles/${miraId}`, { fields: [{ field: choosable.name, value: { type: 'date', value: '1990-05-04' } }] }, member.token);
    }
    await go('/settings/privacy');
    await until(`document.querySelector('[data-ui="privacy-choice"][data-name="visible_to"] input:checked') && ${ui('privacy-defaults')}?.querySelector('input:checked')`, 10000);
    const privacy = await js(`({
        visible: document.querySelector('[data-ui="privacy-choice"][data-name="visible_to"] input:checked')?.value,
        contact: document.querySelector('[data-ui="privacy-choice"][data-name="contactable_by"] input:checked')?.value,
        options: document.querySelectorAll('[data-ui="privacy-choice"][data-name="visible_to"] input').length,
        line: document.querySelector('[data-ui="privacy-choice"][data-name="visible_to"] .settings-choice-line')?.textContent,
        fields: [...document.querySelectorAll('[data-ui="privacy-field"]')].map((f) => f.dataset.field),
        whose: ${ui('settings-whose')}?.textContent })`);
    check(s, "Privacy is the acting profile's: who sees it, each of the five audiences with a line, and who may write to it, as una-rs has them", privacy.visible === 'public' && privacy.contact === 'public' && privacy.options === 5 && privacy.line === words['web.settings.privacy.visible_to.public'] && privacy.whose === active.display_name, privacy);
    await clickOn('[data-ui="privacy-choice"][data-name="visible_to"] input[value="members"]');
    const visibleSaved = await settled(editable, (p) => p.visible_to === 'members');
    await clickOn('[data-ui="privacy-choice"][data-name="contactable_by"] input[value="friends"]');
    const contactSaved = await settled(editable, (p) => p.contactable_by === 'friends');
    // The page says so once the answer is in, which can land a moment after una-rs reads it back.
    const said = '[data-ui="privacy-choice"][data-name="contactable_by"] [data-ui="privacy-said"]';
    await until(`document.querySelector('${said}')?.textContent === ${JSON.stringify(words['web.settings.saved'])}`, 4000);
    const savedSaid = await textOf(said);
    check(s, 'each audience saves as it changes, and says so: una-rs reads members and friends back', visibleSaved && contactSaved && savedSaid === words['web.settings.saved'], { visibleSaved, contactSaved, savedSaid });
    if (choosable) {
        const row = `[data-ui="privacy-field"][data-field="${choosable.name}"]`;
        const listed = await until(q(row), 4000);
        await pick(row, 'friends');
        const fieldSaved = await settled(async () => (await api('GET', `/forms/identity.profile?id=${miraId}`, undefined, member.token)).values, (v) => v[`fields.${choosable.name}.audience`] === 'friends');
        const stays = (await api('GET', `/forms/identity.profile?id=${miraId}`, undefined, member.token)).values[`fields.${choosable.name}`];
        check(s, "a field with a value whose audience she may choose is listed with its audience, and changing it changes only who sees it", listed && fieldSaved && stays === '1990-05-04', { listed, fieldSaved, stays });
    } else check(s, "a field with a value whose audience she may choose is listed with its audience, and changing it changes only who sees it", false, 'no date field shown in the edit form');
    // The default audience for new posts, and the composer starting from it.
    await clickOn('[data-ui="privacy-defaults"] input[value="friends"]');
    const defaultSaved = await settled(() => api('GET', '/me/content-defaults', undefined, member.token), (d) => d.audience === 'friends');
    await js(`Object.keys(localStorage).filter((k) => k.startsWith('una.draft.')).forEach((k) => localStorage.removeItem(k))`);
    await go('/');
    await until(ui('compose-open'), 8000);
    await clickOn('[data-ui="compose-open"]');
    const audienceShown = `document.querySelector('[data-ui="compose-audience"] .ui-select-value')?.textContent.trim() ?? null`;
    const composerDefault = await until(`${audienceShown} === ${JSON.stringify(words['form.audience.friends'])}`, 6000);
    check(s, 'the default audience for new posts saves on Privacy, and the composer starts a new post from it', defaultSaved && composerDefault, { defaultSaved, composer: await js(audienceShown) });
    await api('PUT', '/me/content-defaults', { audience: 'public' }, member.token);
    await api('PATCH', `/profiles/${miraId}`, { visible_to: 'public', contactable_by: 'public' }, member.token);
    if (choosable) await api('PATCH', `/admin/fields/${choosable.id}`, { audience_choosable: false }, admin.token);

    // Blocked and muted: Yuri blocked from his profile, found on the page, unblocked, with Undo; a mute and a dismissal the same.
    const profileMenu = async (value) => {
        await clickOn('[data-ui="profile-header"] [data-ui="menu-trigger"]');
        await until(q(`[data-ui="menu-item"][data-value="${value}"]`), 4000);
        await clickOn(`[data-ui="menu-item"][data-value="${value}"]`);
    };
    const listed = (list) => async () => (await api('GET', `/me/${list}?limit=50`, undefined, member.token)).items.some((c) => c.profile.id === yuriId);
    const yuriRow = (list) => `[data-ui="people-row"][data-list="${list}"][data-profile="${yuriId}"]`;
    await go(`/people/${yuriId}`);
    await until(`${ui('profile-header')} && ${ui('profile-follow')}`, 8000);
    await profileMenu('block');
    await until(ui('profile-ask-confirm'), 6000);
    await clickOn('[data-ui="profile-ask-confirm"]');
    await until(ui('profile-unblock'), 8000);
    const blockedNow = await settled(listed('blocks'), (x) => x);
    await go('/settings/blocked');
    await until(`${q(yuriRow('blocks'))} && document.querySelectorAll('[data-ui="people-list"]').length === 3 && !document.querySelector('[data-ui="people-list"] [aria-busy]')`, 10000);
    const lists = await js(`({
        lists: [...document.querySelectorAll('[data-ui="people-list"]')].map((l) => l.dataset.list),
        about: document.querySelector('[data-ui="people-list"][data-list="blocks"] h2 + p')?.textContent,
        name: document.querySelector('${yuriRow('blocks')} a')?.textContent, href: document.querySelector('${yuriRow('blocks')} a')?.getAttribute('href'),
        button: document.querySelector('${yuriRow('blocks')} [data-ui="people-action"]')?.textContent.trim(),
        empty: [...document.querySelectorAll('[data-ui="people-none"]')].map((n) => n.closest('[data-list]').dataset.list) })`);
    check(s, 'Blocked and muted: three lists on one page, each saying what it does; Yuri, blocked from his profile, in Blocked with a link to him and Unblock', blockedNow && lists.lists.join() === 'blocks,mutes,dismissed' && lists.about === words['web.settings.people.blocks.about'] && lists.name === other.name && lists.href === `/people/${yuriId}` && lists.button === words['web.settings.people.blocks.undo'] && lists.empty.includes('mutes') && lists.empty.includes('dismissed'), lists);
    /** Presses a row's button and waits for the row to say it, and for una-rs to agree. */
    const pressRow = async (list, undone, there) => {
        await clickOn(`${yuriRow(list)} [data-ui="people-action"]`);
        const said = await until(`${q(yuriRow(list))}?.dataset.undone === '${undone}'`, 6000);
        return said && (await settled(listed(list), (x) => x === there));
    };
    const unblocked = await pressRow('blocks', true, false);
    const doneWords = await textOf(`${yuriRow('blocks')} [data-ui="people-done"]`);
    const undoWords = await textOf(`${yuriRow('blocks')} [data-ui="people-action"]`);
    const keptFocus = await js(`document.activeElement?.dataset.ui === 'people-action' && !!document.activeElement.closest('[data-list="blocks"]')`);
    const reblocked = await pressRow('blocks', false, true);
    check(s, 'Unblock is done at once and the row stays, said as Unblocked, with Undo, focus kept; Undo blocks again', unblocked && doneWords === words['web.settings.people.blocks.done'] && undoWords === words['web.settings.people.undo'] && keptFocus && reblocked, { unblocked, doneWords, undoWords, keptFocus, reblocked });
    await pressRow('blocks', true, false);
    // A mute, from his profile's menu.
    await go(`/people/${yuriId}`);
    await until(`${ui('profile-header')} && ${ui('profile-follow')}`, 8000);
    await profileMenu('mute');
    const mutedNow = await settled(listed('mutes'), (x) => x);
    await go('/settings/blocked');
    await until(q(yuriRow('mutes')), 10000);
    const unmuted = await pressRow('mutes', true, false);
    const remuted = await pressRow('mutes', false, true);
    const unmutedAgain = await pressRow('mutes', true, false);
    check(s, 'a mute from his profile is in Muted: Unmute, Undo mutes again, Unmute', mutedNow && unmuted && remuted && unmutedAgain && (await textOf(`${yuriRow('mutes')} [data-ui="people-done"]`)) === words['web.settings.people.mutes.done'], { mutedNow, unmuted, remuted, unmutedAgain });
    // Hidden from People (through the API, as People's row menu does it).
    await api('POST', `/profiles/${yuriId}/dismiss`, undefined, member.token);
    await go('/settings/blocked');
    await until(q(yuriRow('dismissed')), 10000);
    const shownAgain = await pressRow('dismissed', true, false);
    const hiddenAgain = await pressRow('dismissed', false, true);
    const shownAtLast = await pressRow('dismissed', true, false);
    check(s, 'one hidden from People is in Hidden from People: Show in People, Undo hides again', shownAgain && hiddenAgain && shownAtLast && (await textOf(`${yuriRow('dismissed')} [data-ui="people-done"]`)) === words['web.settings.people.dismissed.done'], { shownAgain, hiddenAgain, shownAtLast });

    // Your profiles: her profiles, an organization made from the form, acted as, then deleted. The owner adds the site
    // fields the form is checked with, and removes them after.
    await confirmed(admin);
    const siteFields = [];
    for (const [form, name, type, more] of [['organization', 'size', 'number'], ['organization', 'hours', 'range'], ['organization', 'since', 'date'], ['organization', 'story', 'rich_text'], ['organization', 'must', 'radio', { list: 'Sex', required: true }], ['organization', 'may', 'radio', { list: 'Sex' }], ['person', 'nick', 'text']])
        siteFields.push(await api('POST', '/admin/fields', { form, name: `e2e_${name}`, type, displays: ['signup', 'edit', 'info'], labels: { en: `E2E ${name}` }, ...more }, admin.token));
    // The server's copy of the definitions follows a moment after.
    for (let i = 0; i < 50 && (await api('GET', '/forms/identity.new_profile', undefined, member.token)).fields.filter((f) => f.field.includes('e2e_')).length < siteFields.length; i++) await sleep(100);
    await go('/settings/profiles');
    await until(`document.querySelectorAll('[data-ui="settings-profile"]').length === ${mira.profiles.length}`, 10000);
    const rows = await js(`[...document.querySelectorAll('[data-ui="settings-profile"]')].map((r) => ({ id: r.dataset.profile, kind: r.dataset.kind, acting: r.dataset.acting, chip: !!r.querySelector('[data-ui="profile-acting"]'), switcher: !!r.querySelector('[data-ui="profile-switch"]'), edit: r.querySelector('[data-ui="profile-edit-link"]')?.getAttribute('href'), del: r.querySelector('[data-ui="profile-delete"]')?.getAttribute('aria-disabled') }))`);
    const actingRow = rows.find((r) => r.id === miraId);
    check(s, 'Your profiles: each of the account’s profiles with its kind, Acting now on hers and Switch on the others, Edit to its page, Delete offered as more than one is left', rows.length === mira.profiles.length && actingRow?.chip && !actingRow.switcher && actingRow.edit === `/people/${miraId}` && rows.filter((r) => r.id !== miraId).every((r) => r.switcher && r.kind === 'organization') && rows.every((r) => r.del === null), { rows, profiles: mira.profiles.map((p) => p.kind) });
    await clickOn('[data-ui="profiles-new"]');
    await until(`location.pathname === '/settings/profiles/new' && ${ui('new-profile-form')}`, 10000);
    const newForm = await js(`({ kind: document.querySelector('[data-ui="new-profile-kind"]:checked')?.value, focus: document.activeElement?.getAttribute('name'), h1: document.querySelector('main h1')?.textContent, current: document.querySelector('[data-ui="settings-section"][aria-current]')?.dataset.section, fields: [...document.querySelectorAll('[data-ui="new-profile-field"]')].map((f) => f.dataset.field) })`);
    check(s, "New profile: the form drawn from una-rs's, an organization unless a person is chosen, focus on the name; Your profiles current in the list", newForm.kind === 'organization' && newForm.focus === 'display_name' && newForm.h1 === words['page.new_profile'] && newForm.current === 'profiles' && newForm.fields.includes('visible_to') && !newForm.fields.includes('fields.gender'), newForm);
    const orgName = `Mira Labs ${tag}`;
    await typeText(orgName);
    // Half-typed values, a required choice left out and a handle una-rs refuses: each said at its field, focus on the first.
    const of = (name) => `[data-ui="new-profile-field"][data-field="fields.organization.e2e_${name}"]`;
    const errors = () => js(`Object.fromEntries([...document.querySelectorAll('[data-ui="new-profile-field"]')].flatMap((f) => { const e = [...f.querySelectorAll('[data-ui="field-error"]')].find((x) => x.offsetParent); return e ? [[f.dataset.field.replace('fields.organization.e2e_', ''), e.textContent.trim()]] : []; }))`);
    const marked = () => js(`[...document.querySelectorAll('[data-ui="new-profile-form"] [aria-invalid="true"]')].map((i) => i.name.replace('fields.organization.e2e_', ''))`);
    const make = async (ms = 1500) => {
        const from = sent.length;
        await clickOn('[data-ui="new-profile-save"]');
        await until(`Object.keys(${ui('new-profile-form')} ? {} : { gone: 1 }).length || document.querySelector('[data-ui="new-profile-form"] [data-ui="field-error"]')`, ms);
        await sleep(300);
        return sent.slice(from).filter((r) => r.method === 'POST' && r.url.endsWith('/api/v1/profiles')).length;
    };
    await typeInto(`${of('size')} input`, '1e');
    await typeInto(`${of('hours')} [name$=".min"]`, '9');
    // Its month alone, by the arrow.
    await js(`${q(`${of('since')} input`)}.focus()`);
    await key('ArrowUp');
    const posted = await make();
    const unread = { posted, errors: await errors(), marked: await marked(), focus: await js(`document.activeElement?.getAttribute('name')`) };
    check(s, 'New profile: a number or a date half typed, and half a range, are said at their fields and nothing is sent; each is marked, focus on the first', posted === 0 && unread.errors.size === words['problem.invalid'] && unread.errors.since === words['problem.invalid'] && unread.errors.hours === words['web.problem.half_range'] && unread.marked.join() === 'size,hours.min,hours.max,since' && unread.focus === 'fields.organization.e2e_size', unread);
    if (!(await js(`!!${ui('new-profile-form')}`))) throw new Error('the form was sent with what it could not read');
    // The other type and back: what was typed for this one is still there.
    await typeInto(`${of('size')} input`, '12');
    await typeInto(`${of('hours')} [name$=".max"]`, '17');
    await js(`(() => { const i = ${q(`${of('since')} input`)}; i.value = '1999-02-03'; i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    await typeInto(`${of('story')} textarea`, 'First.\n\nSecond.');
    await clickOn('[data-ui="new-profile-kind"][value="person"]');
    await until(q('[data-field="fields.e2e_nick"] input'), 4000);
    await typeInto('[data-field="fields.e2e_nick"] input', 'Mi');
    const asPerson = await js(`[...document.querySelectorAll('[data-ui="new-profile-field"]')].filter((f) => f.offsetParent).map((f) => f.dataset.field)`);
    // What was wrong with the other type's fields isn't said over this one's.
    const saidOver = await textOf('[data-ui="new-profile-error"]');
    await clickOn('[data-ui="new-profile-kind"][value="organization"]');
    await sleep(200);
    const back = await js(`({ size: ${q(`${of('size')} input`)}?.value, max: ${q(`${of('hours')} [name$=".max"]`)}?.value, story: ${q(`${of('story')} textarea`)}?.value, since: ${q(`${of('since')} input`)}?.value })`);
    check(s, 'New profile: the other type and back, what was typed for this one is kept, and only the chosen type’s fields show', asPerson.includes('fields.e2e_nick') && !asPerson.some((f) => f.startsWith('fields.organization.')) && back.size === '12' && back.max === '17' && back.story === 'First.\n\nSecond.' && back.since === '1999-02-03' && saidOver === null, { asPerson, back, saidOver });
    await typeInto('[data-ui="new-profile-field"] [name="handle"]', 'x');
    await make(4000);
    const refusedAt = { errors: await errors(), marked: await marked(), focus: await js(`document.activeElement?.getAttribute('name')`) };
    // The profile's own rules are read before the site's fields: its handle first, then the choice.
    check(s, 'New profile: a handle una-rs refuses is said under the handle, focus on it', refusedAt.errors.handle === words['web.problem.invalid_handle'] && refusedAt.focus === 'handle', refusedAt);
    await typeInto('[data-ui="new-profile-field"] [name="handle"]', '');
    await key('Backspace');
    for (const [name, value] of [['size', '12'], ['hours', '17']]) if (!(await js(`${q(`${of(name)} ${name === 'hours' ? '[name$=".max"]' : 'input'}`)}.value`))) await typeInto(`${of(name)} ${name === 'hours' ? '[name$=".max"]' : 'input'}`, value);
    await make(4000);
    const mustAt = { errors: await errors(), marked: await marked(), focus: await js(`document.activeElement?.getAttribute('name')`) };
    check(s, 'New profile: a required choice left out is said at it, its buttons marked, focus on the first', mustAt.errors.must === words['problem.required'] && mustAt.marked.length > 1 && mustAt.marked.every((n) => n === 'must') && mustAt.focus === 'fields.organization.e2e_must', mustAt);
    // An optional one starts at Not set, which takes a choice back; a required one offers no such choice.
    const optional = await js(`(() => { const r = [...document.querySelectorAll('${of('may')} input')]; const first = r[0]; const was = first?.checked; r[1]?.click(); first?.click(); return { value: first?.value, words: first?.closest('label').textContent.trim(), was, now: r.find((i) => i.checked)?.value, must: [...document.querySelectorAll('${of('must')} input')].map((i) => i.value) }; })()`);
    check(s, 'New profile: an optional choice starts at Not set and can go back to it', optional.value === '' && optional.words === words['web.form.none'] && optional.was && optional.now === '' && !optional.must.includes(''), optional);
    await js(`${q(`${of('must')} input`)}.click()`);
    await clickOn('[data-ui="new-profile-save"]');
    const madeAt = await until(`/^\\/organizations\\/\\d+$/.test(location.pathname)`, 10000);
    const made = await pageMe();
    const org = made.profiles.find((p) => p.display_name === orgName);
    check(s, 'made: the session acts as the new organization and lands on its page', madeAt && org && made.active_profile_id === org.id && (await where()) === `/organizations/${org.id}`, { at: await where(), acting: made.active_profile_id, org: org?.id });
    const orgFields = Object.fromEntries((await api('GET', `/profiles/${org?.id}/info`, undefined, member.token)).fields.filter((f) => f.name.startsWith('e2e_')).map((f) => [f.name.slice(4), f.value]));
    check(s, 'made with what the form held: formatted text by its paragraphs, a choice never made left out', orgFields.size?.value === 12 && orgFields.hours?.min === 9 && orgFields.hours.max === 17 && orgFields.since?.value === '1999-02-03' && orgFields.story?.value_html === '<p>First.</p><p>Second.</p>' && !!orgFields.must && !orgFields.may, orgFields);
    for (const f of siteFields) await api('DELETE', `/admin/fields/${f.id}`, undefined, admin.token);
    await go('/settings');
    const heading = await until(`${ui('settings-whose')}?.textContent === ${JSON.stringify(orgName)}`, 8000);
    check(s, "the acting profile's group in the list is the organization's now", heading, await textOf('[data-ui="settings-whose"]'));
    await go('/settings/profiles');
    const orgRow = `[data-ui="settings-profile"][data-profile="${org?.id}"]`;
    await until(q(`${orgRow} [data-ui="profile-delete"]`), 8000);
    await clickOn(`${orgRow} [data-ui="profile-delete"]`);
    await until(ui('profile-delete-ask'), 4000);
    const ask = await js(`({ text: document.querySelector('[data-ui="profile-delete-ask"] p')?.textContent, focus: document.activeElement?.dataset.ui })`);
    await clickOn('[data-ui="profile-delete-content"]');
    await clickOn('[data-ui="profile-delete-confirm"]');
    await dialogOpen();
    await until(`document.activeElement?.getAttribute('name') === 'password'`, 4000);
    await typeText(member.password);
    await key('Enter');
    const orgGone = await until(`!${q(orgRow)}`, 15000);
    const after = await pageMe();
    const status = (await fetch(`${API}/profiles/${org?.id}`, { headers: { accept: 'application/json' } })).status;
    check(s, "Delete asks in the row, says it's at once and for good, then the confirmation; the organization is gone, its page 404, and the session acts as her person again", ask.text === fill('web.settings.profiles.delete_text', { name: orgName }) && ask.focus === 'profile-delete-confirm' && orgGone && !after.profiles.some((p) => p.id === org?.id) && after.active_profile_id === miraId && status === 404, { ask, orgGone, acting: after.active_profile_id, status });

    // Your data: a copy of her data asked for in the page (the confirmation she just gave holds; the dialog asks
    // again if it lapsed), built by the worker, then ready with Download; the link is hers alone.
    await go('/settings/data');
    await until(`${ui('export-ask')} || ${ui('export-building')} || ${ui('export-ready')}`, 10000);
    const exportFirst = await js(`({ state: ${ui('settings-export')}?.dataset.state, what: ${ui('settings-export')}.querySelector('p')?.textContent, ask: ${ui('export-ask')}?.textContent ?? null })`);
    check(s, "Download your data says what a copy holds and offers Ask for a copy", exportFirst.state === 'none' && exportFirst.what === words['web.settings.data.export.what'] && exportFirst.ask === words['web.settings.data.export.ask'], exportFirst);
    if (exportFirst.ask) {
        await clickOn('[data-ui="export-ask"]');
        if (await until(`${ui('export-building')} || document.querySelector('[role=dialog] input[name=password]')`, 8000)) {
            if (await js(`!!document.querySelector('[role=dialog] input[name=password]')`)) {
                await until(`document.activeElement?.getAttribute('name') === 'password'`, 4000);
                await typeText(member.password);
                await key('Enter');
            }
        }
    }
    // "Being prepared" shows at once; when another may be asked for comes with the GET /me/export that follows.
    const building = await until(`(${ui('export-building')} && ${ui('export-next')}) || ${ui('export-ready')}`, 10000);
    const buildingSaid = await js(`({ said: ${ui('export-building')}?.textContent ?? null, next: ${ui('export-next')}?.textContent ?? null, ask: !!${ui('export-ask')} })`);
    check(s, "asked: being prepared, a mail to come, when another may be asked for, and no second Ask", building && (buildingSaid.said === words['web.settings.data.export.building'] || buildingSaid.said === null) && !buildingSaid.ask && !!buildingSaid.next, buildingSaid);
    let exported = null;
    for (let i = 0; i < 100 && exported?.export?.state !== 'ready'; i++) {
        exported = await api('GET', '/me/export', undefined, member.token);
        if (exported?.export?.state !== 'ready') await sleep(200);
    }
    await go('/settings/data');
    const readyShown = await until(`${ui('export-ready')} && ${ui('export-download')}`, 10000);
    const readySaid = await js(`({ said: ${ui('export-ready')}?.textContent, download: ${ui('export-download')}?.textContent, next: !!${ui('export-next')} })`);
    check(s, 'built by the worker: ready, with its size and the day it is kept until, and Download', exported?.export?.state === 'ready' && readyShown && readySaid.download === words['web.settings.data.export.download'] && readySaid.next && /\d/.test(readySaid.said ?? ''), { state: exported?.export?.state, readySaid });
    const fetched = await js(`fetch('/api/v1/me/export', { headers: { accept: 'application/json' } }).then((r) => r.json()).then((m) => { const u = new URL(m.export.download_url); return fetch(u.pathname + u.search).then(async (r) => ({ status: r.status, type: r.headers.get('content-type'), zip: new Uint8Array(await r.arrayBuffer()).slice(0, 2).join() === '80,75', path: u.pathname })); })`);
    const link = new URL(exported?.export?.download_url ?? 'http://x/');
    const otherStatus = (await fetch(`${API}${link.pathname.replace(/^\/api\/v1/, '')}${link.search}`, { headers: { authorization: `Bearer ${pager.token}` } })).status;
    check(s, "the download link is present and works for this browser's session: a zip; another account's session gets 404", fetched.status === 200 && fetched.type === 'application/zip' && fetched.zip && fetched.path === '/api/v1/me/export/download' && otherStatus === 404, { fetched, otherStatus });

    // Delete beside Download: it asks in the card first (Cancel gives the focus back and deletes nothing), then the
    // copy goes, its link with it, and the day it counted toward still says when another may be asked for.
    await clickOn('[data-ui="export-delete"]');
    await until(`${ui('export-delete-ask')} && document.activeElement?.dataset.ui === 'export-delete-confirm'`, 4000);
    const asked = await js(`({ text: ${ui('export-delete-ask')}.querySelector('p')?.textContent, confirm: ${ui('export-delete-confirm')}?.textContent, expanded: ${ui('export-delete')}?.getAttribute('aria-expanded'), danger: ${ui('export-delete-confirm')}?.classList.contains('danger') })`);
    await clickOn('[data-ui="export-delete-cancel"]');
    const cancelled = await until(`!${ui('export-delete-ask')} && document.activeElement?.dataset.ui === 'export-delete' && !!${ui('export-download')}`, 4000);
    check(s, 'Delete asks first in the card, focused on its danger button; Cancel deletes nothing and gives the focus back', asked.text === words['web.settings.data.export.delete_text'] && asked.confirm === words['web.settings.data.export.delete_confirm'] && asked.expanded === 'true' && asked.danger && cancelled, { asked, cancelled });
    await clickOn('[data-ui="export-delete"]');
    await until(ui('export-delete-confirm'), 4000);
    await clickOn('[data-ui="export-delete-confirm"]');
    const deletedShown = await until(`!${ui('export-ready')} && !${ui('export-download')} && !!${ui('export-next')} && ${ui('settings-export')}?.dataset.state === 'none'`, 10000);
    const afterDelete = await js(`({ ask: !!${ui('export-ask')}, next: ${ui('export-next')}?.textContent ?? null })`);
    const mineAfter = await api('GET', '/me/export', undefined, member.token);
    const oldLink = (await fetch(`${API}${link.pathname.replace(/^\/api\/v1/, '')}${link.search}`, { headers: { authorization: `Bearer ${member.token}` } })).status;
    check(s, 'confirmed, the copy is gone: no Download, its old link 404, no Ask for a day yet, and when another may be asked for still said', deletedShown && !afterDelete.ask && !!afterDelete.next && mineAfter?.export === null && typeof mineAfter?.next_request_at === 'string' && oldLink === 404, { deletedShown, afterDelete, mineAfter, oldLink });

    // Security for a member: this browser first, nothing changed.
    await go('/settings/security');
    await until(`${ui('sessions-list')} && ${ui('settings-ways')}`, 10000);
    const sec = await js(`({ first: document.querySelector('[data-ui="session"]')?.dataset.current, this: document.querySelector('[data-ui="session"] [data-ui="session-this"]')?.textContent, password: ${ui('settings-password')}?.dataset.state, provider: document.querySelector('[data-ui="settings-provider"][data-provider="${PROVIDER}"]')?.dataset.state ?? null, twoFactor: ${ui('settings-two-factor')}?.dataset.on })`);
    check(s, "Sign-in and security: the password row, the stand-in to link, two-factor off, and this browser first among the sessions", sec.first === 'true' && sec.this === words['web.settings.sessions.this'] && sec.password === 'set' && (sec.provider === null || sec.provider === 'available') && sec.twoFactor === 'false', sec);

    // Phones: one pane at a time, Back to the list, the phone bar kept.
    await viewport(390, 844);
    await go('/settings');
    await until(`${ui('checkup')} && ${ui('settings-list')}`, 10000);
    const phone = await js(`({ checkupFirst: !!(${ui('checkup')}.compareDocumentPosition(${ui('settings-list')}) & 4) || ${ui('checkup')}.getBoundingClientRect().top < ${ui('settings-list')}.getBoundingClientRect().top, sideways: document.documentElement.scrollWidth > document.documentElement.clientWidth, bar: (${ui('tabbar')}?.getBoundingClientRect().height ?? 0) > 0, wide: [...document.querySelectorAll('main *')].filter((e) => e.getBoundingClientRect().right > document.documentElement.clientWidth + 1).slice(0, 4).map((e) => e.tagName + '.' + e.className) })`);
    await clickOn('[data-ui="settings-section"][data-section="security"]');
    await until(`location.pathname === '/settings/security' && ${ui('settings-two-factor')}`, 10000);
    const one = await js(`({ list: getComputedStyle(${ui('settings-list')}).display, back: getComputedStyle(${ui('settings-back')}).display, sideways: document.documentElement.scrollWidth > document.documentElement.clientWidth })`);
    await clickOn('[data-ui="settings-back"]');
    const toList = await until(`location.pathname === '/settings' && getComputedStyle(${ui('settings-list')}).display !== 'none'`, 8000);
    check(s, 'at 390 /settings is the checkup above the list, the phone bar kept; a section is a page of its own with Back to the list; nothing scrolls sideways', phone.checkupFirst && phone.bar && !phone.sideways && one.list === 'none' && one.back !== 'none' && !one.sideways && toList, { phone, one, toList });
    const wide = {};
    for (const [path, ready] of [
        ['/settings/privacy', 'privacy-defaults'],
        ['/settings/blocked', 'people-list'],
        ['/settings/profiles', 'settings-profile'],
        ['/settings/profiles/new', 'new-profile-form'],
        ['/settings/data', 'delete-form'],
    ]) {
        await go(path);
        await until(ui(ready), 10000);
        await sleep(200);
        const sideways = await js(`document.documentElement.scrollWidth > document.documentElement.clientWidth`);
        if (sideways) wide[path] = await js(`[...document.querySelectorAll('main *')].filter((e) => e.getBoundingClientRect().right > document.documentElement.clientWidth + 1).slice(0, 4).map((e) => e.tagName + '.' + e.className)`);
    }
    check(s, "at 390 stage 4l's sections (Privacy, Blocked and muted, Your profiles, New profile, Your data) scroll nothing sideways", Object.keys(wide).length === 0, wide);
    await js(`document.documentElement.dir = 'rtl'`);
    await media({ dark: true });
    await go('/settings/security');
    await until(`${ui('settings-two-factor')} && ${ui('sessions-list')}`, 10000);
    await js(`document.documentElement.dir = 'rtl'`);
    await sleep(150);
    const rtl = await js(`({ sideways: document.documentElement.scrollWidth > document.documentElement.clientWidth, bg: getComputedStyle(document.body).backgroundColor })`);
    check(s, 'right to left and dark at 390, nothing scrolls sideways', !rtl.sideways && rtl.bg === 'rgb(10, 10, 12)', rtl);
    await shot('settings-security-390-dark-rtl');
    await js(`document.documentElement.dir = 'ltr'`);
    await media();
    await viewport(1280, 800);
    // Keyboard alone: from the first section's link, Tab reaches the next and Enter opens it.
    await go('/settings');
    await until(ui('settings-list'), 8000);
    await js(`document.querySelector('[data-ui="settings-section"][data-section="account"]').focus()`);
    await key('Tab');
    const tabbed = await js(`document.activeElement?.dataset.section ?? null`);
    await key('Enter');
    const entered = await until(`location.pathname === '/settings/security' && document.activeElement?.tagName === 'H1'`, 8000);
    check(s, 'by keyboard: Tab moves through the list, Enter opens a section with focus on its heading', tabbed === 'security' && entered, { tabbed, at: await where(), focus: await focused() });
    await shot('settings-security-1280-light');
    await clearSession();

    // ---------- The editor: linking the stand-in ----------
    const edaPerson = { sub: `eda-${tag}`, email: editor.email, email_verified: true, name: 'Eda Provider' };
    const edaElsewhere = { sub: `eda2-${tag}`, email: `web-e2e-eda-elsewhere-${tag}@example.test`, email_verified: true, name: 'Eda Elsewhere' };
    if (idp && PROVIDER) {
        await signInAs(editor, { code: true });
        await go('/settings/security');
        await until(`document.querySelector('[data-ui="settings-provider"][data-provider="${PROVIDER}"]')`, 10000);
        const before = await js(`({ state: document.querySelector('[data-ui="settings-provider"][data-provider="${PROVIDER}"]').dataset.state, safe: document.querySelector('[data-ui="settings-provider"][data-provider="${PROVIDER}"] [data-ui="settings-keep-safe"]')?.textContent ?? null })`);
        check(s, 'a provider not linked: Link, and with two-factor on, which address keeps it safe', before.state === 'available' && before.safe === fill('web.settings.providers.keep_safe', { email: editor.email }), before);
        idp.person = edaPerson;
        await clickOn(`[data-ui="settings-provider"][data-provider="${PROVIDER}"] [data-ui="settings-link"]`);
        await dialogOpen();
        await until(`document.activeElement?.getAttribute('name') === 'password'`, 4000);
        await typeText(editor.password);
        await typeInto('[role=dialog] input[name=code]', await nextCode(editor));
        await key('Enter');
        const landed = await until(`location.pathname === '/settings/security' && document.querySelector('[data-ui="settings-provider"][data-provider="${PROVIDER}"]')?.dataset.state === 'linked'`, 20000);
        // Focus follows the row a moment after it is drawn.
        await until(`document.activeElement?.closest('[data-provider]')?.dataset.provider === ${JSON.stringify(PROVIDER)}`, 4000);
        const after = await js(`({ said: ${ui('settings-ways-said')}?.textContent, focus: document.activeElement?.dataset.provider ?? document.activeElement?.closest('[data-provider]')?.dataset.provider ?? null, vouch: !!document.querySelector('[data-ui="settings-provider"][data-provider="${PROVIDER}"] [data-ui="settings-vouch"]'), email: document.querySelector('[data-ui="settings-provider"][data-provider="${PROVIDER}"] [data-ui="settings-provider-email"]')?.textContent })`);
        const linkedApi = (await api('GET', '/me/external-identities', undefined, editor.token)).find((l) => l.provider === PROVIDER);
        check(s, "Link: the confirmation first, then the provider, and the callback's `linked` lands back on Security, said, with focus on the new row", landed && after.said === fill('web.settings.providers.linked', { name: linkedApi?.name ?? '' }) && after.focus === PROVIDER && linkedApi?.vouches === true && !after.vouch, { landed, after, linkedApi });
        // Removing it (the confirmation still open), then a person whose address differs: the warning.
        await clickOn(`[data-ui="settings-provider"][data-provider="${PROVIDER}"] [data-ui="settings-remove"]`);
        await until(ui('settings-remove-ask'), 4000);
        const asked = await textOf('[data-ui="settings-remove-ask"] p');
        await clickOn('[data-ui="settings-remove-confirm"]');
        const removed = await until(`document.querySelector('[data-ui="settings-provider"][data-provider="${PROVIDER}"]')?.dataset.state === 'available'`, 10000);
        check(s, 'Remove asks first ("signed out everywhere else"), then the row offers Link again', removed && asked === fill('web.settings.providers.remove_text', { name: linkedApi?.name ?? '' }), { asked, removed });
        idp.person = edaElsewhere;
        await clickOn(`[data-ui="settings-provider"][data-provider="${PROVIDER}"] [data-ui="settings-link"]`);
        await until(`location.pathname === '/settings/security' && document.querySelector('[data-ui="settings-provider"][data-provider="${PROVIDER}"]')?.dataset.state === 'linked'`, 20000);
        await until(`document.querySelector('[data-ui="settings-provider"][data-provider="${PROVIDER}"] [data-ui="settings-vouch"]')`, 4000);
        const warn = await textOf(`[data-ui="settings-provider"][data-provider="${PROVIDER}"] [data-ui="settings-vouch"] p`);
        await clickOn(`[data-ui="settings-provider"][data-provider="${PROVIDER}"] [data-ui="settings-vouch-more"]`);
        const explained = await until(ui('settings-vouch-explained'), 3000);
        check(s, "a link to a person whose address differs doesn't vouch: the warning on its row, and What this means", warn === fill('web.settings.providers.vouch', { name: linkedApi?.name ?? '', email: editor.email }) && explained, warn);
        await go('/settings');
        await until(ui('checkup'), 8000);
        const counted = await js(`({ kinds: [...document.querySelectorAll('[data-ui="checkup-item"]')].map((i) => i.dataset.kind), mark: !!document.querySelector('[data-ui="settings-section"][data-section="security"] [data-ui="settings-mark"]') })`);
        check(s, 'with two-factor on the checkup counts it, and Security carries the mark', counted.kinds.includes('vouch') && counted.mark, counted);
        // The checkup's link names the row, which the links the screen has draw at once: focus doesn't wait for them to
        // be asked again, and their answer doesn't take it from where the reader has gone since. The answer is held
        // here, by the only handler: an earlier scenario's would let it go.
        let held = null;
        const restore = alone('Fetch.requestPaused', (p) => void (held = p.requestId));
        await send('Fetch.enable', { patterns: [{ urlPattern: '*/api/v1/me/external-identities' }] });
        const heldNow = async () => {
            for (let n = 0; n < 80 && !held; n++) await sleep(50);
            return held;
        };
        const onRow = (state) => `location.pathname === '/settings/security' && document.activeElement?.id === 'provider-${PROVIDER}' && document.activeElement.dataset.state === '${state}'`;
        const heard = () => js(`performance.getEntriesByType('resource').filter((e) => e.name.endsWith('/me/external-identities')).length`);
        const answers = await heard();
        await clickOn('[data-ui="checkup-vouch"]');
        const asking = !!(await heldNow());
        const early = await until(onRow('linked'), 4000);
        await js(`document.querySelector('[data-ui="settings-section"][data-section="account"]').focus()`);
        const unanswered = (await heard()) === answers;
        await send('Fetch.continueRequest', { requestId: held });
        held = null;
        const came = await until(`performance.getEntriesByType('resource').filter((e) => e.name.endsWith('/me/external-identities')).length > ${answers}`, 8000);
        await sleep(300);
        const stayed = await js(`document.activeElement?.dataset.section ?? null`);
        check(s, "the checkup's link to a provider's row gives it focus as it is drawn, while the links are asked again, and their answer doesn't take focus back", asking && early && unanswered && came && stayed === 'account', { asking, early, unanswered, came, stayed });
        // The link removed in another tab meanwhile, as the answer says: the row is drawn anew, and keeps the focus.
        await clickOn('[data-ui="settings-section"][data-section="account"]');
        await until(`location.pathname === '/settings/account'`, 8000);
        await js(`history.go(-2)`);
        await until(`location.pathname === '/settings' && document.querySelector('[data-ui="checkup-vouch"]')`, 8000);
        await clickOn('[data-ui="checkup-vouch"]');
        const askedAgain = !!(await heldNow());
        const onOld = await until(onRow('linked'), 4000);
        await send('Fetch.fulfillRequest', { requestId: held, responseCode: 200, responseHeaders: [{ name: 'content-type', value: 'application/json' }], body: Buffer.from('[]').toString('base64') });
        const onNew = await until(onRow('available'), 4000);
        check(s, 'a link removed elsewhere meanwhile: the row is drawn anew as one to link, with the focus', askedAgain && onOld && onNew, { askedAgain, onOld, onNew, focus: await focused() });
        await send('Fetch.disable');
        restore();
        await clearSession();
    }

    // ---------- The page editor: two-factor, codes, sessions, the password ----------
    await signInAs(pager, { code: true });
    await go('/settings/security');
    await until(`${ui('settings-two-factor')}?.dataset.on === 'true'`, 10000);
    const pia = await api('GET', '/me', undefined, pager.token);
    const left = await textOf('[data-ui="settings-recovery-left"]');
    check(s, 'two-factor on: the recovery codes left, as /me counts them', typeof pia.account.recovery_codes_left === 'number' && !!left?.includes(String(pia.account.recovery_codes_left)), { left, api: pia.account.recovery_codes_left });
    await js(`window.__blobs = []; (() => { const o = URL.createObjectURL; URL.createObjectURL = (b) => { window.__blobs.push(b); return o.call(URL, b); }; })()`);
    await clickOn('[data-ui="settings-recovery-new"]');
    const asks = await dialogOpen();
    const dialog = await js(`({ password: !!document.querySelector('[role=dialog] input[name=password]'), code: !!document.querySelector('[role=dialog] input[name=code]'), providers: document.querySelectorAll('[role=dialog] [data-ui="confirm-provider"]').length, focus: document.activeElement?.getAttribute('name') })`);
    check(s, "a write that needs a confirmation opens the dialog: the password and, with two-factor on, the code; no provider for an account without links", asks && dialog.password && dialog.code && dialog.providers === 0 && dialog.focus === 'password', dialog);
    await typeText(pager.password);
    await typeInto('[role=dialog] input[name=code]', await nextCode(pager));
    await key('Enter');
    const codes = await until(`document.querySelectorAll('[data-ui="recovery-code-list"] li').length === 10`, 10000);
    await dialogGone();
    const shownCodes = await js(`[...document.querySelectorAll('[data-ui="recovery-code-list"] code')].map((c) => c.textContent)`);
    const doneDisabled = await js(`${ui('recovery-done')}.getAttribute('aria-disabled')`);
    await clickOn('[data-ui="recovery-download"]');
    await sleep(200);
    const file = await js(`window.__blobs[0] ? window.__blobs[0].text() : null`);
    check(s, 'confirmed, the write goes again: ten new codes shown once, Done waiting for the box; Download makes the file in the page with every code', codes && doneDisabled === 'true' && file && shownCodes.every((c) => file.includes(c)) && file.includes(pager.email), { codes: shownCodes.length, doneDisabled, file: file?.slice(0, 60) });
    await clickOn('[data-ui="recovery-kept"]');
    await clickOn('[data-ui="recovery-done"]');
    const kept = await until(`${ui('settings-two-factor-said')}?.textContent === ${JSON.stringify(words['web.settings.recovery.saved'])}`, 4000);
    const leftNote = await textOf('[data-ui="confirmed-left"]');
    check(s, 'Done says they are in use; the page says how long changes need no confirmation', kept && /\b(9|10)\b/.test(leftNote ?? ''), { kept, leftNote });
    // Turned off with a code alone, within the confirmation.
    await clickOn('[data-ui="settings-two-factor-turn-off"]');
    await until(`${ui('settings-two-factor-off')}`, 4000);
    const offForm = await js(`({ code: !!document.querySelector('[data-ui="settings-two-factor-off"] input[name=code]'), password: !!document.querySelector('[data-ui="settings-two-factor-off"] input[name=password]'), focus: document.activeElement?.getAttribute('name') })`);
    await typeText(await nextCode(pager));
    await key('Enter');
    const off = await until(`${ui('settings-two-factor')}?.dataset.on === 'false'`, 10000);
    check(s, 'Turn off asks the code alone while the confirmation is open, and two-factor is off', off && offForm.code && !offForm.password && offForm.focus === 'code' && !(await api('GET', '/me', undefined, pager.token)).account.two_factor, offForm);
    // Set up again: the QR code drawn in the page, the secret to type, the first code, the codes.
    await clickOn('[data-ui="settings-two-factor-set-up"]');
    await until(`${ui('two-factor-qr')} && ${ui('two-factor-secret')}`, 10000);
    const secret = (await textOf('[data-ui="two-factor-secret"]')).replace(/\s+/g, '');
    const scanned = await js(`(async () => {
        if (typeof BarcodeDetector !== 'function') return 'no BarcodeDetector';
        const svg = new XMLSerializer().serializeToString(${ui('two-factor-qr')});
        const img = new Image(); img.src = 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(svg); await img.decode();
        const c = document.createElement('canvas'); c.width = 400; c.height = 400; c.getContext('2d').drawImage(img, 0, 0, 400, 400);
        const found = await new BarcodeDetector({ formats: ['qr_code'] }).detect(c);
        return found[0]?.rawValue ?? null; })()`);
    check(s, 'the QR code is drawn in the page and reads back as the otpauth address with the secret shown beside it', scanned === 'no BarcodeDetector' || (typeof scanned === 'string' && scanned.startsWith('otpauth://totp/') && scanned.includes(`secret=${secret}`)), { scanned, secret: secret.length });
    pager.secret = base32(secret);
    pager.lastStep = -1;
    await typeInto('[data-ui="two-factor-scan"] input[name=code]', await nextCode(pager));
    await key('Enter');
    await until(`document.querySelectorAll('[data-ui="recovery-code-list"] li').length === 10`, 10000);
    await clickOn('[data-ui="recovery-kept"]');
    await clickOn('[data-ui="recovery-done"]');
    const on = await until(`${ui('settings-two-factor')}?.dataset.on === 'true'`, 8000);
    check(s, 'set up: the first code from the app turns it on, its recovery codes shown once', on && (await api('GET', '/me', undefined, pager.token)).account.two_factor, await textOf('[data-ui="settings-two-factor-said"]'));
    // The person Eda linked can't be linked to another account.
    if (idp && PROVIDER) {
        idp.person = edaElsewhere;
        await clickOn(`[data-ui="settings-provider"][data-provider="${PROVIDER}"] [data-ui="settings-link"]`);
        const taken = await until(`location.pathname === '/settings/security' && ${ui('settings-link-refused')}`, 20000);
        check(s, "linking a person another account has linked is refused, said on Security in the catalog's words", taken && (await textOf('[data-ui="settings-link-refused"]')) === words['problem.external_identity_taken'], await textOf('[data-ui="settings-link-refused"]'));
    }
    // A session signed out from the list: the Node token's.
    const nodeSession = (await api('GET', '/me/sessions', undefined, pager.token)).find((x) => x.current);
    await until(`document.querySelector('[data-ui="session"][data-id="${nodeSession.id}"]')`, 8000);
    await clickOn(`[data-ui="session"][data-id="${nodeSession.id}"] [data-ui="session-sign-out"]`);
    const gone = await until(`!document.querySelector('[data-ui="session"][data-id="${nodeSession.id}"]')`, 8000);
    check(s, 'Sign out on a session ends it: gone from the list, its token refused', gone && (await tokenStatus(pager.token)) === 401, { gone });
    // The password changed: her other sessions end.
    const login = await (await fetch(`${API}/auth/login`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ email: pager.email, password: pager.password, client: 'native' }) })).json();
    const verified = login.status === 'two_factor_required' ? await (await fetch(`${API}/auth/2fa/verify`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ challenge: login.challenge, code: await nextCode(pager) }) })).json() : login;
    const second = verified.session?.token;
    await go('/settings/security');
    await until(ui('settings-password-open'), 8000);
    await clickOn('[data-ui="settings-password-open"]');
    await until(`document.activeElement?.getAttribute('name') === 'current_password'`, 4000);
    await typeText(pager.password);
    const newPassword = `${pager.password}-new`;
    await typeInto('[data-ui="settings-password-form"] input[name=new_password]', newPassword);
    await key('Enter');
    const changed = await until(`${ui('settings-password-said')}?.textContent === ${JSON.stringify(words['web.settings.password.changed'])}`, 10000);
    check(s, 'Change password with the current one: said, and her other sessions are refused', changed && second && (await tokenStatus(second)) === 401, { changed, second: !!second });
    pager.password = newPassword;
    await clearSession();

    // ---------- Ana, without a password: the stand-in confirms ----------
    const ana = people.ana;
    if (ana) {
        await throughProvider(ana.person, ana.account);
        await go('/settings/account');
        await until(ui('settings-email-change'), 8000);
        await watchWindows();
        await clickOn('[data-ui="settings-email-change"]');
        await until(`document.activeElement?.getAttribute('name') === 'email'`, 4000);
        const noPassword = !(await js(`!!document.querySelector('[data-ui="settings-email-form"] input[name=current_password]')`));
        const newEmail = `web-e2e-ana-new-${tag}@example.test`;
        await typeText(newEmail);
        const from = sent.length;
        await key('Enter');
        await dialogOpen();
        const offer = await js(`({ password: !!document.querySelector('[role=dialog] input[name=password]'), code: !!document.querySelector('[role=dialog] input[name=code]'), providers: [...document.querySelectorAll('[role=dialog] [data-ui="confirm-provider"]')].map((b) => b.textContent.trim()), mail: ${q('[role=dialog] [data-ui="confirm-mail"]')}?.textContent.trim() })`);
        const name = (await api('GET', '/system/discovery')).sign_in.providers.find((p) => p.id === PROVIDER).name;
        check(s, 'the dialog for an account without a password: the code first (two-factor), Continue with the stand-in, and the mail instead; no password', noPassword && !offer.password && offer.code && JSON.stringify(offer.providers) === JSON.stringify([fill('web.sign_in.with', { name })]) && offer.mail === words['web.confirm.mail.instead'], offer);
        await shot('confirm-provider-1280-light');
        await typeInto('[role=dialog] input[name=code]', await nextCode(ana.account));
        await clickOn('[role=dialog] [data-ui="confirm-provider"]');
        const through = await dialogGone();
        const pending = await until(`${ui('settings-email-pending')}`, 10000);
        await until(`window.__wins.every((w) => w?.closed)`, 4000);
        const wins = await js(`window.__wins.map((w) => w?.closed ?? null)`);
        const emailPosts = sent.slice(from).filter((r) => r.method === 'POST' && r.url.endsWith('/api/v1/me/email')).length;
        const apiEmail = await api('GET', '/me/email', undefined, ana.account.token);
        check(s, 'the window opens, comes back from the provider, closes; the waiting write goes once more and is made', through && pending && JSON.stringify(wins) === '[true]' && emailPosts === 2 && apiEmail.pending === newEmail, { wins, emailPosts, pending: apiEmail.pending });
        await clickOn('[data-ui="settings-email-cancel"]');
        const cancelled = await until(`!${ui('settings-email-pending')}`, 8000);
        check(s, 'a change waiting for its link can be cancelled', cancelled && (await api('GET', '/me/email', undefined, ana.account.token)).pending === null, cancelled);
        // Her only way in can't be removed.
        await go('/settings/security');
        await until(`document.querySelector('[data-ui="settings-provider"][data-provider="${PROVIDER}"]')?.dataset.state === 'linked'`, 10000);
        const last = await js(`(() => { const row = document.querySelector('[data-ui="settings-provider"][data-provider="${PROVIDER}"]'); const b = row.querySelector('[data-ui="settings-remove"]'); return { disabled: b.getAttribute('aria-disabled'), reason: document.getElementById(b.getAttribute('aria-describedby'))?.textContent.trim(), password: !!row.querySelector('[data-ui="settings-last-way"] a') }; })()`);
        await clickOn(`[data-ui="settings-provider"][data-provider="${PROVIDER}"] [data-ui="settings-remove"]`);
        const noAsk = !(await js(`!!${ui('settings-remove-ask')}`));
        check(s, "Remove on the only way in is refused before it's pressed: aria-disabled, its reason and what settles it", last.disabled === 'true' && last.reason?.startsWith(words['web.settings.providers.last']) && last.password && noAsk, last);
        // A new session (the confirmation was this one's): the window blocked, so this tab instead.
        await throughProvider(ana.person, ana.account);
        await go('/settings/security');
        await until(ui('settings-password-open'), 10000);
        await js(`window.open = () => null`);
        await clickOn('[data-ui="settings-password-open"]');
        await until(`document.activeElement?.getAttribute('name') === 'new_password'`, 4000);
        const first = `${randomish(tag)}-first-Pw`;
        await typeText(first);
        await key('Enter');
        await dialogOpen();
        await typeInto('[role=dialog] input[name=code]', await nextCode(ana.account));
        await clickOn('[role=dialog] [data-ui="confirm-provider"]');
        const blocked = await until(`${q('[data-ui="confirm"]')}?.dataset.view === 'blocked'`, 4000);
        await typeInto('[role=dialog] input[name=code]', await nextCode(ana.account));
        // The page this tab leaves is at the same address: wait for the one it comes back to.
        await js('window.__left = true');
        await clickOn('[data-ui="confirm-this-tab"]');
        const back = await until(`!window.__left && location.pathname === '/settings/security' && document.documentElement.dataset.ready !== undefined && ${ui('settings-password-open')}`, 20000);
        const confirmedNow = (await pageMe()).confirmed_until;
        check(s, 'a blocked window: Continue in this tab goes to the provider and back to the page, confirmed', blocked && back && !!confirmedNow, { blocked, back, confirmedNow });
        await clickOn('[data-ui="settings-password-open"]');
        await until(`document.activeElement?.getAttribute('name') === 'new_password'`, 4000);
        await typeText(first);
        await key('Enter');
        const set = await until(`${ui('settings-password-said')}?.textContent === ${JSON.stringify(words['web.settings.password.set_done'])}`, 10000);
        const removable = await until(`document.querySelector('[data-ui="settings-provider"][data-provider="${PROVIDER}"] [data-ui="settings-remove"]')?.getAttribute('aria-disabled') === null`, 8000);
        check(s, 'pressed again, a first password is set without asking; then Remove is allowed', set && removable && (await pageMe()).account.has_password, { set, removable });
        ana.account.password = first;
        await clearSession();
    }

    // ---------- Bea: an unconfirmed address, then the mail ----------
    const bea = people.bare;
    if (bea) {
        await throughProvider(bea.person, null);
        await go('/settings');
        await until(ui('checkup'), 10000);
        const items = await js(`({ kinds: [...document.querySelectorAll('[data-ui="checkup-item"]')].map((i) => i.dataset.kind), marks: [...document.querySelectorAll('[data-ui="settings-mark"]')].map((m) => m.closest('[data-section]').dataset.section) })`);
        check(s, "the checkup for an unconfirmed address and one link: Confirm your email with Resend, and one way to sign in; their sections marked", JSON.stringify(items.kinds) === JSON.stringify(['email', 'one_way']) && items.marks.includes('account') && items.marks.includes('security'), items);
        await clickOn('[data-ui="checkup-resend"]');
        const resent = await until(ui('checkup-resent'), 6000);
        check(s, 'Resend sends the link again and says so', resent && (await textOf('[data-ui="checkup-resent"]')) === fill('web.settings.email.resent', { email: bea.email }), await textOf('[data-ui="checkup-resent"]'));
        await shot('settings-checkup-1280-light');
        verifyEmail(bea.email);
        // The mail's code, typed into the waiting dialog.
        await go('/settings/account');
        await until(ui('settings-email-change'), 8000);
        await clickOn('[data-ui="settings-email-change"]');
        await until(`document.activeElement?.getAttribute('name') === 'email'`, 4000);
        await typeText(`web-e2e-bea-new-${tag}@example.test`);
        await key('Enter');
        await dialogOpen();
        const before = mailCount(bea.email);
        await clickOn('[role=dialog] [data-ui="confirm-mail"]');
        const waiting = await until(`${q('[data-ui="confirm"]')}?.dataset.view === 'mail' && document.activeElement?.getAttribute('name') === 'email_code'`, 8000);
        const mail = await mailed(bea.email, before);
        check(s, 'Email me a link: the dialog waits for the mailed code, its field focused; the mail has a code and a link', waiting && mail?.code && mail?.token, { waiting, code: !!mail?.code, token: !!mail?.token });
        if (mail?.code) {
            await typeText(mail.code.toLowerCase().replace('-', ' '));
            await key('Enter');
            const viaCode = (await dialogGone()) && (await until(ui('settings-email-pending'), 8000));
            check(s, 'the code from the mail confirms (case and dashes aside), and the waiting write goes', viaCode, await textOf('[data-ui="settings-email-pending"]'));
            await clickOn('[data-ui="settings-email-cancel"]');
            await until(`!${ui('settings-email-pending')}`, 8000);
        }
        // The mail's link, opened in another tab of this browser: the waiting tab sends its write.
        await throughProvider(bea.person, null);
        await go('/settings/account');
        await until(ui('settings-email-change'), 8000);
        await clickOn('[data-ui="settings-email-change"]');
        await until(`document.activeElement?.getAttribute('name') === 'email'`, 4000);
        await typeText(`web-e2e-bea-link-${tag}@example.test`);
        await key('Enter');
        await dialogOpen();
        const before2 = mailCount(bea.email);
        await clickOn('[role=dialog] [data-ui="confirm-mail"]');
        await until(`${q('[data-ui="confirm"]')}?.dataset.view === 'mail'`, 8000);
        const mail2 = await mailed(bea.email, before2);
        if (mail2?.token) {
            await send('Runtime.evaluate', { expression: `window.__link = window.open(${JSON.stringify(`/confirm?token=${mail2.token}`)}, '_blank')`, userGesture: true });
            const waitsForPress = await until(`window.__link?.document?.querySelector('[data-ui="confirm-page-submit"]')`, 10000);
            const posted = await js(`window.__link.performance.getEntriesByType('resource').filter((r) => r.name.endsWith('/api/v1/me/confirm')).length`);
            await js(`window.__link.document.querySelector('[data-ui="confirm-page-submit"]').click()`);
            const linkDone = await until(`window.__link.document.querySelector('[data-ui="confirm-page-done"]')`, 10000);
            const viaLink = (await dialogGone()) && (await until(ui('settings-email-pending'), 8000));
            check(s, "the mailed link's page waits for its press, confirms, and the waiting tab sends its write", waitsForPress && posted === 0 && linkDone && viaLink, { waitsForPress, posted, linkDone, viaLink });
            await js(`window.__link.close()`);
            await clickOn('[data-ui="settings-email-cancel"]');
            await until(`!${ui('settings-email-pending')}`, 8000);
        } else check(s, "the mailed link's page waits for its press, confirms, and the waiting tab sends its write", false, 'no mail in the log');
        await clearSession();
    }

    // ---------- Your data: the owner refused, then Bea's account deleted, last of all ----------
    /** Types the site's word for delete and ticks "also delete what I wrote" when asked. */
    const fillDeletion = async ({ content = false } = {}) => {
        await typeInto('[data-ui="delete-word"]', words['web.settings.data.delete.word'].toLowerCase());
        if (content) await clickOn('[data-ui="delete-content"]');
    };
    /** Answers the confirm dialog with the password, and the authenticator's code when it asks for one. */
    const confirmInDialog = async (account, password) => {
        await typeInto('[role=dialog] input[name=password]', password);
        if (await js(`!!document.querySelector('[role=dialog] input[name=code]')`)) await typeInto('[role=dialog] input[name=code]', await nextCode(account));
        await clickOn('[role=dialog] [data-ui="confirm-form"] button[type=submit]');
    };
    if (ownerJar.length) {
        await clearSession();
        await send('Network.setCookies', { cookies: ownerJar });
        const admins = (await api('GET', '/admin/accounts?role=admin&limit=5', undefined, admin.token)).items.length;
        await go('/settings/data');
        await until(`${ui('delete-form')} && ${ui('settings-export')}`, 10000);
        const before = await js(`({ holds: ${ui('delete-holds')}?.textContent ?? null, password: !!${ui('delete-password')}, export: ${ui('settings-export')}.querySelector('p')?.textContent })`);
        check(s, "Your data for the site's owner: what a copy of their data holds, said; deletion's blockers said before the button, and no password field (the confirm dialog asks)", before.holds === words['web.settings.data.delete.owner'] && !before.password && before.export === words['web.settings.data.export.what'], before);
        if (admins === 1) {
            await clickOn('[data-ui="delete-account"]');
            const wordAsked = await until(`${ui('delete-word')}?.getAttribute('aria-invalid') === 'true' && document.activeElement?.dataset.ui === 'delete-word'`, 4000);
            await fillDeletion();
            await clickOn('[data-ui="delete-account"]');
            // Unless this session confirmed in the last ten minutes, the dialog asks first.
            const asked = await until(`!!document.querySelector('[role=dialog]') || !!${ui('delete-error')}`, 10000) && (await js(`!!document.querySelector('[role=dialog]')`));
            if (asked) await confirmInDialog(admin, admin.password);
            const refused = await until(ui('delete-error'), 10000);
            const said = await textOf('[data-ui="delete-error"]');
            const still = (await api('GET', '/me', undefined, admin.token)).account.email === admin.email;
            check(s, "the word is asked first; then the site's last administrator is refused in the catalog's words, and nothing is deleted", wordAsked && refused && [words['problem.last_admin'], words['problem.last_owner']].includes(said) && still, { wordAsked, said, still });
        }
        await clearSession();
    }

    // Bea, whose only way in is the stand-in: her last profile isn't offered for deletion, then her account goes.
    if (bea) {
        await throughProvider(bea.person, null);
        await go('/settings/profiles');
        await until(ui('profile-delete'), 10000);
        const last = await js(`(() => { const b = ${ui('profile-delete')}; return { disabled: b.getAttribute('aria-disabled'), reason: document.getElementById(b.getAttribute('aria-describedby'))?.textContent.trim(), link: document.querySelector('[data-ui="profiles-kept"] a')?.getAttribute('href') }; })()`);
        await clickOn('[data-ui="profile-delete"]');
        const noAsk = !(await js(`!!${ui('profile-delete-ask')}`));
        check(s, "the account's last profile isn't offered for deletion, with why and Your data to go to", last.disabled === 'true' && last.reason?.startsWith(words['web.settings.profiles.last']) && last.link === '/settings/data' && noAsk, last);
        await clickOn('[data-ui="profiles-kept"] a');
        await until(`location.pathname === '/settings/data' && ${ui('delete-form')}`, 10000);
        const box = await js(`({ items: [...document.querySelectorAll('[data-ui="settings-delete"] .settings-facts li')].map((l) => l.textContent), holds: !!${ui('delete-holds')}, password: !!${ui('delete-password')} })`);
        check(s, 'Delete your account says what happens, at once and for good, and what stays; for an account without a password it asks none', box.items[0] === words['web.settings.data.delete.at_once'] && box.items.length === 3 && !box.holds && !box.password, box);
        await watchWindows();
        await fillDeletion({ content: true });
        const from = sent.length;
        await clickOn('[data-ui="delete-account"]');
        await dialogOpen();
        const offer = await js(`[...document.querySelectorAll('[role=dialog] [data-ui="confirm-provider"]')].length`);
        await clickOn('[role=dialog] [data-ui="confirm-provider"]');
        const home = await until(`location.pathname === '/' && ${ui('toast')}?.textContent.includes(${JSON.stringify(words['web.settings.data.deleted'])})`, 20000);
        const posts = sent.slice(from).filter((r) => r.method === 'POST' && r.url.endsWith('/api/v1/me/delete')).length;
        const gone = await js(`fetch('/api/v1/me', { headers: { accept: 'application/json' } }).then((r) => r.status)`);
        check(s, 'the confirmation through the stand-in, then the account is deleted: the app signs out and says so on the home page', offer === 1 && home && posts === 2 && gone === 401 && !(await js(`!!${ui('member-home')}`)), { offer, home, posts, gone });
        // Signing in through the stand-in as her again finds no account: its link went with it.
        await clearSession();
        await go('/sign-in');
        idp.person = bea.person;
        await until(q(button), 8000);
        await clickOn(button);
        const noAccount = await until(`!!document.querySelector('[data-ui="external"]') && !${ui('member-home')} && (!!document.querySelector('[data-ui="external"] form') || !!document.querySelector('[data-ui="external"] [data-ui="form-error"]'))`, 15000);
        check(s, "her link to the stand-in went with the account: signing in as her again doesn't reach an account", noAccount, await js(`document.body.innerText.slice(0, 200)`));
        await clearSession();
    }
    await go('/');
}

/** Some letters of the run's own, for a password nobody else has. */
const randomish = (tag) => `${tag}${Math.random().toString(36).slice(2, 10)}`;
