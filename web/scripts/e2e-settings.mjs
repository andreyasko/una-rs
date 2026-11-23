// Stage 4k's browser checks (docs/web-member-settings.md, "Checks"), run by scripts/e2e.mjs with its tools (`t`);
// `E2E_ONLY=settings` runs them alone. In the whole run they come last, since they end sessions and change how
// accounts sign in:
//
// - the member (Mira): the list and the pane at 1280 and 390, Back between sections, the checkup against what /me
//   says, Account's language and theme, Notifications in its new place, Switch, right to left and dark;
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
//   "Email me a link", the code from the mail (read from the server's log), and its link opened in another tab.
//
// No account of its own (the run is at ten sign-ups an hour). Sign-ins: Mira, Eda and Pia once each by password
// (Pia once more through the API, for a session the password change ends), the provider accounts through the
// stand-in, which counts nothing.

import { readFileSync } from 'node:fs';

export async function settingsChecks(t) {
    const { API, api, go, js, until, key, typeText, clickOn, check, ui, send, sleep, viewport, media, sent, words, focused, shot, signInAs, clearSession, nextCode, base32, verifyEmail, idp, PROVIDER, BASE, member, pager, editor, people, tag } = t;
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
    check(s, 'at 1280 /settings is the list beside the checkup: the account’s sections, then the acting profile’s under its name, with Switch', JSON.stringify(index.sections) === JSON.stringify(['account', 'security', 'notifications']) && index.current === null && index.side && index.h1 === words['web.settings.title'] && index.title.includes(`${words['web.settings.title']} · `) && index.whose === active.display_name && index.switcher === mira.profiles.length > 1, index);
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
    const forward = await until(`location.pathname === '/settings/account' && ${ui('settings-account')}`, 8000);
    check(s, 'Back and Forward move between the checkup and a section', backed && forward, await where());

    // Language and theme, saved as they change.
    await js(`(() => { const s = ${ui('settings-language')}; s.value = 'ru'; s.dispatchEvent(new Event('change', { bubbles: true })); })()`);
    const ru = await until(`document.documentElement.lang === 'ru'`, 8000);
    const locale = (await api('GET', '/me', undefined, member.token)).account.locale;
    check(s, "Account's language is the account's: the page in Russian, /me's locale ru", ru && locale === 'ru' && (await js(`document.querySelector('main h1').textContent`)) === 'Аккаунт', { ru, locale });
    await js(`(() => { const s = ${ui('settings-language')}; s.value = 'en'; s.dispatchEvent(new Event('change', { bubbles: true })); })()`);
    await until(`document.documentElement.lang === 'en'`, 8000);
    await clickOn('[data-ui="settings-theme"][value="dark"]');
    const dark = await js(`[document.documentElement.dataset.theme, localStorage.getItem('una.theme')]`);
    await clickOn('[data-ui="settings-theme"][value="system"]');
    const system = await js(`[document.documentElement.dataset.theme ?? null, localStorage.getItem('una.theme')]`);
    check(s, 'Appearance is for this browser: Dark sets it, Device takes it away', dark[0] === 'dark' && dark[1] === 'dark' && system[0] === null && system[1] === null, { dark, system });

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
    await js(`document.documentElement.dir = 'rtl'`);
    await media({ dark: true });
    await go('/settings/security');
    await until(`${ui('settings-two-factor')} && ${ui('sessions-list')}`, 10000);
    await js(`document.documentElement.dir = 'rtl'`);
    await sleep(150);
    const rtl = await js(`({ sideways: document.documentElement.scrollWidth > document.documentElement.clientWidth, bg: getComputedStyle(document.body).backgroundColor })`);
    check(s, 'right to left and dark at 390, nothing scrolls sideways', !rtl.sideways && rtl.bg === 'rgb(15, 16, 20)', rtl);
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
        await clickOn('[data-ui="confirm-this-tab"]');
        const back = await until(`location.pathname === '/settings/security' && ${ui('settings-password-open')}`, 20000);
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
    await go('/');
}

/** Some letters of the run's own, for a password nobody else has. */
const randomish = (tag) => `${tag}${Math.random().toString(36).slice(2, 10)}`;
