// The sign-up page and the pages its mail and a forgotten password lead to, run by scripts/e2e.mjs with its tools
// (`t`): a guest signs up on UI SDK's fields (each with an example in it, the password's rule under it and checked as
// it is typed, a too-short one held back before it is sent, the server's refusal said under its field until the field
// is edited, a taken email said, the Birthday picked in the app's calendar and sent), lands signed in with the toast
// that a link went out and the frame's notice to confirm the address (the address, Resend with its wait, Change
// address, Collapse for the session, opened again by a write it refuses, nothing shifted for it on load, and the
// home's composer saying why), confirms the address from the mail in another tab (`/verify-email`) while the notice
// leaves this one without a reload, as a transition (scripts/e2e-transitions.mjs, `standingLeaves`), then asks for a
// reset (`/forgot-password`), sets a new password from the mailed link (`/reset-password`) and signs in with it.
// Links that aren't good say so, and so does the first link once Resend sent another. The sign-in page leads to
// sign-up and to the reset. An optional choice starts at one that says none, and what can't be read is said before
// anything is sent. Then, as a guest, a mail's unsubscribe link (`/unsubscribe`), whose button alone switches
// the account's emails off, a request for an invitation (`/request-invite`), refused and then sent, and a message to
// the site (`/contact`), refused under its fields and then sent and mailed; signed in, its name and email are filled in.
//
// Mail is the server's log (scripts/e2e-server.sh, E2E_SERVER_LOG). una-rs takes ten sign-ups an hour from one
// address, and the run spends all ten through the API: each sign-up here comes from an address of its own
// (`X-Forwarded-For`, which the run's server reads one hop of), private, so no block list is asked about it.
//
// Words are compared with the catalog the server serves (`t.words`). It starts and ends with no session.

import { randomBytes } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { browserClient } from './e2e-sync.mjs';
import { standingLeaves } from './e2e-transitions.mjs';

export async function signUpChecks(t) {
    const { go, js, until, key, typeText, clickOn, check, ui, send, sleep, clearSession, words, fill, focused, BASE, CDP_PORT, member, admin, confirmed, api, tag, siteName } = t;
    const s = 'sign-up';
    const q = (selector) => `document.querySelector(${JSON.stringify(selector)})`;
    const typeInto = async (selector, text) => {
        await js(`(() => { const i = ${q(selector)}; i.focus(); i.select?.(); })()`);
        await typeText(text);
    };
    const at = (path) => `location.origin === ${JSON.stringify(BASE)} && location.pathname === ${JSON.stringify(path)} && document.documentElement.dataset.ready !== undefined`;
    const me = () => js(`fetch('/api/v1/me', { headers: { accept: 'application/json' } }).then((r) => (r.ok ? r.json() : null))`);
    /** The newest mail to `email` in the server's log with a link to `page`, after `after` of them: its token. */
    const mailed = async (email, page, after = 0) => {
        const file = process.env.E2E_SERVER_LOG;
        if (!file) return null;
        for (let i = 0; i < 100; i++) {
            const lines = readFileSync(file, 'utf8')
                .replace(/\u001b\[[0-9;]*m/g, '')
                .split('\n')
                .filter((l) => l.includes('email not sent') && l.includes(email) && l.includes(`/${page}?token=`));
            if (lines.length > after) return { token: new RegExp(`/${page}\\?token=([A-Za-z0-9_.~-]+)`).exec(lines[lines.length - 1])?.[1] ?? null, count: lines.length };
            await sleep(100);
        }
        return null;
    };
    /** Sends this browser's next requests as from another address, until `undefined`. */
    const from = (ip) => send('Network.setExtraHTTPHeaders', { headers: ip ? { 'X-Forwarded-For': ip } : {} });
    const address = () => `10.${randomBytes(1)[0]}.${randomBytes(1)[0]}.${1 + (randomBytes(1)[0] % 250)}`;

    await clearSession();

    // What can't be read never reaches una-rs, so the page says it. A site may ask an optional choice and a range,
    // which this one doesn't: they are added to the form as the page reads it, for this visit alone.
    await go('/sign-in');
    await until(`document.querySelector('a[href="/sign-up"]')`, 8000);
    await js(`(() => {
        window.__registers = [];
        const send = window.fetch;
        const asked = (field, widget, choices) => ({ field: 'fields.' + field, widget, choices, options: null, accept: null, link: null, label_key: null, audience: null, when: null, entry: { list: 'fields', name: field, value_type: widget === 'range' ? 'range' : 'text' } });
        window.fetch = async (url, init) => {
            if (String(url).includes('/auth/register')) window.__registers.push(JSON.parse(init?.body ?? 'null'));
            const answer = await send(url, init);
            if (!String(url).includes('/forms/identity.register')) return answer;
            const form = await answer.json();
            form.fields.push(asked('size', 'radio', [{ value: 's', label_key: 'web.form.none' }]), asked('span', 'range', null));
            return new Response(JSON.stringify(form), { status: 200, headers: { 'content-type': 'application/json' } });
        };
    })()`);
    await clickOn('a[href="/sign-up"]');
    await until(`${at('/sign-up')} && ${q('[name="fields.span.min"]')}`, 8000);
    const none = await js(`[...document.querySelectorAll('[name="fields.size"]')].map((r) => [r.value, r.checked, r.closest('label').textContent.trim()])`);
    await typeInto('[data-ui="sign-up-form"] [name=display_name]', 'Half Range');
    await typeInto('[data-ui="sign-up-form"] [name=email]', `web-e2e-half-${tag}@example.test`);
    await typeInto('[data-ui="sign-up-form"] [name=password]', `a long password ${tag}`);
    await typeInto('[name="fields.span.min"]', '3');
    await key('Enter');
    await until(`${q('[name="fields.span.min"]')}?.getAttribute('aria-invalid') === 'true'`, 8000);
    const half = await js(`(() => {
        const i = ${q('[name="fields.span.min"]')};
        return { says: i.closest('fieldset').querySelector('[data-ui="field-error"]')?.textContent.trim(), focused: document.activeElement === i, sent: window.__registers.length, at: location.pathname };
    })()`);
    check(s, "an optional choice starts at one that says none, and a range with one end is said under it and focused, nothing sent", none[0]?.join('|') === `|true|${words['web.form.none']}` && half.says === words['web.problem.half_range'] && half.focused && half.sent === 0 && half.at === '/sign-up', { none, half });

    // The sign-in page leads here, and to the reset.
    await go('/sign-in');
    await until(`document.querySelector('a[href="/sign-up"]')`, 8000);
    await clickOn('a[href="/sign-up"]');
    const reached = await until(`${at('/sign-up')} && ${ui('sign-up-form')}`, 8000);
    check(s, "the sign-in page's Sign up leads to the sign-up form, drawn by the app", reached, await js('location.pathname'));

    const min = (await js(`fetch('/api/v1/forms/identity.register').then((r) => r.json())`)).schema.properties.password.minLength;
    const form = await js(`(() => {
        const f = ${ui('sign-up-form')};
        const label = (name) => f.querySelector('[name="' + name + '"]')?.labels?.[0]?.textContent.trim() ?? null;
        const p = f.querySelector('[name=password]');
        return {
            title: document.title,
            heading: f.querySelector('h1')?.textContent.trim(),
            fields: [...f.querySelectorAll('input, select, textarea')].map((i) => i.name),
            name: label('display_name'),
            password: label('password'),
            passwordType: p?.type,
            passwordFill: p?.autocomplete,
            minlength: p?.minLength,
            examples: ['display_name', 'handle', 'email'].map((n) => f.querySelector('[name="' + n + '"]')?.placeholder ?? ''),
            rule: [...f.querySelectorAll('[data-ui="password-rules"] li')].map((li) => [li.dataset.state, li.textContent.trim()]),
            toggle: !!f.querySelector('[data-ui="password-toggle"]'),
            // Sign-up asks no gender by default (20261204000100), and no native select is left.
            noGender: !f.querySelector('[name="fields.gender"]') && !f.querySelector('select'),
            date: !!f.querySelector('[data-ui="date-trigger"]') && f.querySelector('input[type=hidden][name="fields.birthday"]') !== null,
            // A text field, the date and the password are one height (controls.css --field-size).
            heights: [f.querySelector('[name=email]'), f.querySelector('.ui-date-field'), f.querySelector('.ui-password')].map((e) => e?.getBoundingClientRect().height),
            required: ['display_name', 'email', 'password'].every((n) => f.querySelector('[name="' + n + '"]')?.required) && !f.querySelector('[name=handle]')?.required,
            notice: [...f.querySelectorAll('[data-ui="signup-notice"] a')].map((a) => [a.getAttribute('href'), a.target]),
            signIn: f.querySelector('[data-ui="sign-in-instead"] a')?.getAttribute('href'),
        };
    })()`);
    check(
        s,
        "the form is identity.register's on UI SDK: the name, a handle, the email and a new password with UNA's words and an example in each, the password's rule from the site's setting, the birthday in the app's date picker and no gender, every field one height, the agreement's links in a new tab, and sign-in instead",
        form.title === `${words['page.sign_up']} · ${siteName}` &&
            form.heading === words['page.sign_up'] &&
            ['display_name', 'handle', 'email', 'password'].every((n) => form.fields.includes(n)) &&
            form.fields.some((n) => n.startsWith('fields.')) &&
            !form.fields.includes('client') &&
            !form.fields.includes('invite') &&
            form.name === words['form.identity.register.display_name'] &&
            form.password === words['form.identity.register.password'] &&
            form.passwordType === 'password' &&
            form.passwordFill === 'new-password' &&
            typeof min === 'number' &&
            form.minlength === min &&
            form.examples.join('|') === [words['form.identity.display_name.placeholder'], words['form.identity.handle.placeholder'], words['form.identity.email.placeholder']].join('|') &&
            form.rule.length === 1 &&
            form.rule[0][0] === 'todo' &&
            form.rule[0][1].includes(String(min)) &&
            form.toggle &&
            form.noGender &&
            form.date &&
            form.heights.every((h) => h > 0 && h === form.heights[0]) &&
            form.required &&
            form.notice.length === 2 &&
            form.notice.every(([, target]) => target === '_blank') &&
            form.signIn === '/sign-in',
        { ...form, min },
    );

    // What the page sends to sign up, kept to read back.
    await js(`(() => {
        window.__registers = [];
        const send = window.fetch;
        window.fetch = (url, init) => {
            if (String(url).includes('/auth/register')) window.__registers.push(JSON.parse(init?.body ?? 'null'));
            return send(url, init);
        };
    })()`);
    const registers = () => js('window.__registers.length');

    const email = `web-e2e-signup-${tag}@example.test`;
    const name = 'Sam Signup';
    const fillIn = async (values) => {
        for (const [field, value] of Object.entries(values)) await typeInto(`[data-ui="sign-up-form"] [name="${field}"]`, value);
    };

    // A password too short: its rule says so and the field takes focus, before anything is sent; typing more meets it.
    await from(address());
    await fillIn({ display_name: name, handle: `sam${tag}`, email, password: 'short' });
    await key('Enter');
    await until(`${q('[data-ui="sign-up-form"] [name=password]')}?.getAttribute('aria-invalid') === 'true'`, 8000);
    const rule = () => js(`${q('[data-ui="password-rules"] li')}?.dataset.state`);
    const short = await js(`(() => {
        const p = ${q('[data-ui="sign-up-form"] [name=password]')};
        return { focused: document.activeElement === p, name: ${q('[data-ui="sign-up-form"] [name=display_name]')}.value, at: location.pathname };
    })()`);
    const shortRule = await rule();
    const shortSent = await registers();
    await js(`${q('[data-ui="sign-up-form"] [name=password]')}.focus()`);
    await key('End');
    await typeText(' and then some');
    const met = await until(`${q('[data-ui="password-rules"] li')}?.dataset.state === 'met' && ${q('[data-ui="sign-up-form"] [name=password]')}.getAttribute('aria-invalid') !== 'true'`, 5000);
    check(
        s,
        "a password shorter than the site's rule is held back with the rule marked and the field focused, nothing sent and nothing lost; typing more meets the rule and clears the field",
        shortRule === 'unmet' && short.focused && short.name === name && short.at === '/sign-up' && shortSent === 0 && met,
        { ...short, shortRule, shortSent, met },
    );

    // The server's refusal of a field (the password is the email) is said under it until the field is edited.
    await from(address());
    await fillIn({ password: email });
    await key('Enter');
    await until(`${q('[data-ui="field-password"] [data-ui="field-error"]')}?.checkVisibility()`, 8000);
    const refused = await js(`(() => {
        const p = ${q('[data-ui="sign-up-form"] [name=password]')};
        const said = [...document.querySelectorAll('[data-ui="field-password"] [data-ui="field-error"]')].filter((e) => e.checkVisibility()).map((e) => e.textContent.trim());
        return { said, focused: document.activeElement === p, invalid: p.getAttribute('aria-invalid') };
    })()`);
    await js(`${q('[data-ui="sign-up-form"] [name=password]')}.focus()`);
    await key('End');
    await typeText('!');
    const cleared = await until(`![...document.querySelectorAll('[data-ui="field-password"] [data-ui="field-error"]')].some((e) => e.checkVisibility()) && ${q('[data-ui="sign-up-form"] [name=password]')}.getAttribute('aria-invalid') !== 'true'`, 5000);
    check(
        s,
        "the server's refusal of a field is said under it in the problem's words and focused, and goes once the field is edited",
        refused.said.join('|') === words['problem.same_as_email'] && refused.focused && refused.invalid === 'true' && cleared,
        { ...refused, cleared },
    );

    // An email that has an account: said, and nobody is signed in.
    await from(address());
    await fillIn({ email: member.email, password: `a long password ${tag}` });
    await key('Enter');
    await until(ui('form-error'), 8000);
    const taken = await js(`${ui('form-error')}?.textContent.trim()`);
    check(s, 'an email that has an account is said in the problem\'s words, and nobody is signed in', taken === words['problem.email_taken'] && (await me()) === null, taken);

    // The sign-up, with the Birthday picked: signed in here, on to the home, told a link went out.
    const password = `a long password ${tag}`;
    await from(address());
    await fillIn({ email, password });
    await clickOn('[data-ui="sign-up-form"] [data-ui="date-trigger"]');
    await until(`${ui('date-popup')}?.matches(':popover-open')`, 5000);
    // A year far back from its select, as a person picks one; the grid turns to it.
    await js(`(() => { const y = ${q('[data-ui="date-popup"] select:last-of-type')}; y.value = '1990'; y.dispatchEvent(new Event('input', { bubbles: true })); y.dispatchEvent(new Event('change', { bubbles: true })); })()`);
    await until(`${q('[data-ui="date-popup"] td[data-value]:not([data-outside])')}?.dataset.value.startsWith('1990-')`, 3000);
    await clickOn('[data-ui="date-popup"] td[data-value]:not([data-outside])');
    await until(`!!${q('[data-ui="sign-up-form"] input[type=hidden][name="fields.birthday"]')}?.value && !${ui('date-popup')}?.matches(':popover-open')`, 5000);
    const birthday = await js(`${q('[data-ui="sign-up-form"] input[type=hidden][name="fields.birthday"]')}.value`);
    await clickOn('[data-ui="sign-up-form"] button[type=submit]');
    const home = await until(`${at('/')} && ${ui('member-home')}`, 15000);
    await until(`document.querySelector('[data-ui="toast"]')`, 5000);
    const toast = await js(`document.querySelector('[data-ui="toast"]')?.textContent ?? ''`);
    const signed = await me();
    const posted = (await js('window.__registers ?? []')).at(-1)?.fields ?? [];
    check(
        s,
        "a sign-up signs the new member in here, sends the Birthday picked, and says a link to confirm the address went out",
        home &&
            signed?.account.email === email &&
            toast.includes(words['web.sign_up.done']) &&
            toast.includes(fill('web.sign_up.done.text', { email })) &&
            /^1990-\d\d-\d\d$/.test(birthday) &&
            !posted.some((f) => f.field === 'gender') &&
            posted.some((f) => f.field === 'birthday' && f.value?.value === birthday),
        { home, who: signed?.account.email, toast, birthday, posted },
    );
    await from(undefined);

    // Until the address is confirmed the frame says so above the page, from its first paint, with what to do: the
    // address, a link sent again, a way to change it. The home's empty feed and its composer say why too.
    await until(ui('standing'), 5000);
    const standing = () =>
        js(`(() => {
            const n = ${ui('standing')};
            const main = document.querySelector('main');
            return {
                state: n?.dataset.state ?? null,
                folded: n ? n.dataset.folded !== undefined : null,
                title: n?.querySelector('h2')?.textContent.trim() ?? null,
                text: n?.querySelector('[data-ui="standing-text"]')?.textContent.trim() ?? null,
                resend: n?.querySelector('[data-ui="standing-resend"]')?.textContent.trim() ?? null,
                waiting: n?.querySelector('[data-ui="standing-resend"]')?.getAttribute('aria-disabled') ?? null,
                change: n?.querySelector('[data-ui="standing-change"]')?.getAttribute('href') ?? null,
                expanded: n?.querySelector('[data-ui="standing-fold"]')?.getAttribute('aria-expanded') ?? null,
                said: n?.querySelector('[data-ui="standing-said"]')?.textContent.trim() ?? null,
                above: !!n && !!main && !!(n.compareDocumentPosition(main) & Node.DOCUMENT_POSITION_FOLLOWING) && n.getBoundingClientRect().bottom <= main.getBoundingClientRect().top + 1,
                focused: !!n && document.activeElement === n,
                empty: document.querySelector('[data-ui="feed-empty"]')?.dataset.reason ?? null,
                feeds: [...document.querySelectorAll('[data-ui="feed"]')].map((f) => [f.dataset.feed, f.querySelectorAll('[data-ui="feed-card"], [data-ui="feed-row"]').length, !!f.querySelector('[data-ui="feed-empty"]')]),
                compose: document.querySelector('[data-ui="compose-open"]')?.getAttribute('aria-disabled') ?? null,
                composeWhy: document.querySelector('[data-ui="compose-limited"]')?.textContent.trim() ?? null,
                described: document.querySelector('[data-ui="compose-open"]')?.getAttribute('aria-describedby') === document.querySelector('[data-ui="compose-limited"]')?.id,
            };
        })()`);
    await until(`document.querySelector('[data-ui="feed-empty"], [data-ui="feed-card"], [data-ui="feed-row"]')`, 8000);
    const unconfirmed = await standing();
    check(
        s,
        "a new member's frame says to confirm the email above the page, naming the address, with Resend and Change address; the home's composer stays and says why it is off, and an empty feed of theirs would say why too",
        unconfirmed.state === 'unconfirmed' &&
            unconfirmed.title === words['web.standing.unconfirmed.title'] &&
            unconfirmed.text === fill('web.standing.unconfirmed.text', { email }) &&
            unconfirmed.resend === words['web.standing.resend'] &&
            unconfirmed.change === '/settings/account#email' &&
            unconfirmed.above &&
            unconfirmed.feeds.every(([, cards, empty]) => cards > 0 || empty) &&
            (unconfirmed.feeds.every(([, cards]) => cards > 0) || unconfirmed.empty === 'unconfirmed') &&
            unconfirmed.compose === 'true' &&
            unconfirmed.composeWhy === words['web.standing.compose.unconfirmed'] &&
            unconfirmed.described,
        unconfirmed,
    );

    // Drawn with the page: a load moves nothing for it.
    await go('/');
    await until(`${ui('standing')} && document.querySelector('[data-ui="feed-empty"], [data-ui="feed-card"]')`, 8000);
    await sleep(500);
    const shifts = await js(`(window.__shifts ?? []).filter((x) => x.moved.some((m) => m.includes('standing') || m.startsWith('main')))`);
    check(s, 'the notice is drawn with the first paint at its size: nothing shifts for it as the page loads', shifts.length === 0 && (await standing()).state === 'unconfirmed', shifts);

    const first = await mailed(email, 'verify-email');
    check(s, 'a mail with a link to confirm the address went out', !!first?.token, first);

    // Resend sends another link, then waits a minute, saying so.
    await clickOn('[data-ui="standing-resend"]');
    await until(`${ui('standing-said')}?.textContent.trim()`, 8000);
    const resent = await standing();
    const again = await mailed(email, 'verify-email', 1);
    check(
        s,
        'Resend has another link sent, says where, and counts down before the next',
        resent.said === fill('web.standing.resent', { email }) && resent.waiting === 'true' && resent.resend !== words['web.standing.resend'] && !!again?.token && again.count === 2,
        { ...resent, again },
    );

    // Collapsed, it stays so for the session; a write refused for the standing opens it again and moves focus to it.
    await clickOn('[data-ui="standing-fold"]');
    await until(`${ui('standing')}?.dataset.folded !== undefined`, 3000);
    await go('/');
    await until(`${ui('standing')} && document.querySelector('[data-ui="compose-open"]')`, 8000);
    const folded = await standing();
    await clickOn('[data-ui="compose-open"]');
    await until(`${ui('standing')}?.dataset.folded === undefined && document.activeElement === ${ui('standing')}`, 3000);
    const revealed = await standing();
    check(
        s,
        "Collapse folds the notice to its title for the session, not away; pressing the composer's line opens it again with focus on it",
        folded.folded === true && folded.text === null && folded.resend === null && folded.expanded === 'false' && folded.title === words['web.standing.unconfirmed.title'] && revealed.folded === false && revealed.focused && revealed.expanded === 'true' && !(await until(ui('composer') + '?.querySelector(".ProseMirror, [contenteditable]")', 300)),
        { folded, revealed },
    );

    // A write the server refuses for the standing (Follow, 403 email_unverified) does the same from anywhere.
    await clickOn('[data-ui="standing-fold"]');
    await until(`${ui('standing')}?.dataset.folded !== undefined`, 3000);
    const author = await js(`document.querySelector('[data-ui="feed-card"] a[href^="/people/"]')?.getAttribute('href') ?? null`);
    let refusedFollow = null;
    if (author) {
        await go(author);
        await until(`${ui('profile-follow')} && ${ui('standing')}?.dataset.folded !== undefined`, 8000);
        await clickOn('[data-ui="profile-follow"]');
        const opened = await until(`${ui('standing')}?.dataset.folded === undefined && document.activeElement === ${ui('standing')}`, 5000);
        refusedFollow = { author, opened, following: await js(`${ui('profile-follow')}?.getAttribute('aria-pressed')`), state: (await standing()).state };
    }
    check(
        s,
        'a write refused for the standing (Follow) opens the folded notice and moves focus to it, and follows nobody',
        !!refusedFollow?.opened && refusedFollow.following === 'false' && refusedFollow.state === 'unconfirmed',
        refusedFollow,
    );
    await go('/');
    await until(`${ui('standing')} && document.querySelector('[data-ui="compose-open"]')`, 8000);

    // The mail's link, opened in another tab, confirms the address after a press; the notice leaves this tab as it
    // is, without a reload, as a transition. The link mailed first stopped working when Resend sent another.
    if (again?.token) {
        await js('window.__stayed = true');
        // What the menu shows members alone: Feed, Messages.
        const forMembers = `['/feed', '/messages'].map((path) => !!document.querySelector('nav a[href="' + path + '"]'))`;
        const menuBefore = await js(forMembers);
        const b = await browserClient(CDP_PORT);
        let opened = null;
        const left = await standingLeaves(t, async () => {
            // In the background, as a link opened from the mail: this tab stays the one shown.
            const { result } = await b.send('Target.createTarget', { url: `${BASE}/verify-email?token=${again.token}`, background: true });
            const sessionId = (await b.send('Target.attachToTarget', { targetId: result.targetId, flatten: true })).result.sessionId;
            const there = async (expression) => (await b.send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true }, sessionId)).result?.result?.value;
            const wait = async (expression, ms = 8000) => {
                for (const t0 = Date.now(); Date.now() - t0 < ms; await sleep(50)) if (await there(`!!(${expression})`).catch(() => false)) return true;
                return false;
            };
            const waited = (await wait(ui('verify-confirm'))) && (await there(`${ui('verify-email')}.dataset.step`)) === 'confirm';
            await there(`${ui('verify-confirm')}.click()`);
            const done = await wait(`${ui('verify-email')}?.dataset.step === 'done'`);
            await wait(`document.activeElement?.dataset.ui === 'outcome'`, 3000);
            opened = { waited, done, focus: await there(`document.activeElement?.textContent.trim() ?? null`), targetId: result.targetId };
        });
        await b.send('Target.closeTarget', { targetId: opened?.targetId }).catch(() => {});
        b.close();
        check(
            s,
            'the link waits for its button, then confirms the address, the outcome focused',
            !!opened?.waited && !!opened?.done && opened?.focus === words['web.verify.done'],
            opened,
        );
        const confirmed = await standing();
        const stayed = await js('window.__stayed === true');
        const after = await me();
        check(
            s,
            "confirmed in another tab, the notice leaves this one without a reload, and the composer here opens",
            left && stayed && confirmed.state === null && confirmed.compose === null && confirmed.composeWhy === null && after?.standing?.state === null && after?.account.email_verified === true,
            { left, stayed, confirmed, after: after?.standing },
        );
        await until(`${forMembers}.every(Boolean)`, 5000);
        const menuAfter = await js(forMembers);
        check(
            s,
            "the menu here takes what only members see, without a reload",
            !menuBefore.some(Boolean) && menuAfter.every(Boolean) && (await js('window.__stayed === true')),
            { menuBefore, menuAfter },
        );

        await go(`/verify-email?token=${again.token}`);
        await clickOn('[data-ui="verify-confirm"]');
        await until(ui('form-error'), 8000);
        const spent = await js(`[${ui('form-error')}?.textContent.trim(), !!${ui('verify-resend')}, !!${ui('verify-confirm')}]`);
        check(s, "a spent link says so, and a member signed in may have a new one sent", spent[0] === words['problem.invalid_token'] && spent[1] && !spent[2], spent);
        await go(`/verify-email?token=${first.token}`);
        await clickOn('[data-ui="verify-confirm"]');
        const retired = await until(`${ui('form-error')}?.textContent.trim() === ${JSON.stringify(words['problem.invalid_token'])}`, 8000);
        check(s, 'the link mailed before Resend no longer works', retired, await js(`${ui('form-error')}?.textContent`));
    }

    // A forgotten password: the mail, and a new password from its link.
    await clearSession();
    await go('/sign-in');
    await until(`document.querySelector('a[href="/forgot-password"]')`, 8000);
    await clickOn('a[href="/forgot-password"]');
    await until(`${at('/forgot-password')} && ${ui('forgot-password')}`, 8000);
    const resets = (await mailed(email, 'reset-password', -1))?.count ?? 0;
    await typeInto('[data-ui="forgot-password"] input[name=email]', email);
    await key('Enter');
    const sent = await until(`${ui('forgot-password')}?.dataset.step === 'sent'`, 8000);
    const sentWords = await js(`${ui('forgot-sent')}?.textContent.trim()`);
    check(s, "the reset page asks the email, has the mail sent, and says the same whoever asks", sent && sentWords === fill('web.recover.sent.text', { email }) && (await focused()).includes(words['web.recover.sent.title']), sentWords);
    const reset = await mailed(email, 'reset-password', resets);
    check(s, 'a mail with a reset link went out', !!reset?.token, reset);

    await go('/reset-password?token=not-a-token');
    await typeInto('[data-ui="reset-password"] input[name=password]', `another long password ${tag}`);
    await key('Enter');
    await until(ui('form-error'), 8000);
    const bad = await js(`[${ui('form-error')}?.textContent.trim(), ${ui('reset-again')}?.getAttribute('href')]`);
    check(s, "a reset link that isn't good says so and leads to a new one", bad[0] === words['problem.invalid_token'] && bad[1] === '/forgot-password', bad);

    if (reset?.token) {
        const fresh = `another long password ${tag}`;
        await go(`/reset-password?token=${reset.token}`);
        await until(`${q('[data-ui="reset-password"] [data-ui="password-rules"] li')}`, 5000);
        const field = await js(`[${q('[data-ui="reset-password"] input[name=password]')}?.autocomplete, ${q('[data-ui="reset-password"] input[name=password]')}?.labels?.[0]?.textContent.trim(), ${q('[data-ui="reset-password"] [data-ui="password-rules"] li')}?.textContent.includes(${JSON.stringify(String(min))})]`);
        await typeInto('[data-ui="reset-password"] input[name=password]', fresh);
        await key('Enter');
        const changed = await until(`${ui('reset-password')}?.dataset.step === 'done'`, 8000);
        check(s, 'a new password is set from the link, with the site\'s rule under it, and the page leads to sign-in', changed && field[0] === 'new-password' && field[1] === words['form.identity.password.new_password'] && field[2] && (await js(`${ui('reset-sign-in')}?.getAttribute('href')`)) === '/sign-in', field);
        await clickOn('[data-ui="reset-sign-in"]');
        await until(`document.querySelector('input[name=email]')`, 8000);
        await typeInto('input[name=email]', email);
        await typeInto('input[name=password]', fresh);
        await key('Enter');
        const signedIn = await until(`${ui('member-home')}`, 10000);
        check(s, 'the new password signs in', signedIn && (await me())?.account.email === email, await js('location.pathname'));
    }

    // ---------- An email's unsubscribe link, and asking for an invitation, as a guest ----------
    // Someone follows the new account, whose mail about it isn't held for more (the site's wait is two minutes).
    const sam = await me();
    await confirmed(admin);
    const group = async (key) => (await api('GET', '/admin/settings', undefined, admin.token)).find((g) => g.key === key).value;
    const held = await group('notify');
    await api('PUT', '/admin/settings/notify', { ...held, email_hold_seconds: 0 }, admin.token);
    await api('POST', `/profiles/${sam.active_profile_id}/follow`, {}, member.token);
    const link = await mailed(email, 'unsubscribe');
    await api('PUT', '/admin/settings/notify', held, admin.token);
    // Read with a session of its own, as the page is a guest's.
    const samToken = (await api('POST', '/auth/login', { email, password: `another long password ${tag}`, client: 'native' })).session.token;
    const emails = async () => (await api('GET', '/me', undefined, samToken)).account.email_notifications;
    await clearSession();
    const unsubscribes = () => js(`performance.getEntriesByType('resource').filter((r) => r.name.includes('/api/v1/email/unsubscribe')).length`);
    if (link?.token) {
        await go(`/unsubscribe?token=${link.token}`);
        await until(ui('unsubscribe-confirm'), 8000);
        const opened = await js(`({ step: ${ui('unsubscribe')}?.dataset.step, heading: document.querySelector('main h1')?.textContent.trim(), buttons: document.querySelectorAll('[data-ui="unsubscribe"] button').length })`);
        const asIs = (await unsubscribes()) === 0 && (await emails());
        check(s, "an email's unsubscribe link opens a page with one button, and changes nothing by itself", opened.step === 'ask' && opened.heading === words['page.unsubscribe'] && opened.buttons === 1 && asIs, { ...opened, asIs });
        await clickOn('[data-ui="unsubscribe-confirm"]');
        const said = await until(`${ui('unsubscribe')}?.dataset.step === 'done'`, 8000);
        await sleep(300);
        const off = !(await emails());
        const settings = await js(`${ui('unsubscribe-settings')}?.getAttribute('href')`);
        check(s, 'the button switches those emails off, says so with focus there, and leads to the notification settings', said && off && settings === '/settings/notifications' && (await focused()).includes(words['web.unsubscribe.done'].slice(0, 20)), { said, off, settings, focus: await focused() });
    } else check(s, "an email's unsubscribe link opens a page with one button, and changes nothing by itself", false, 'no mail in the log');
    await go('/unsubscribe?token=not-a-token');
    await until(ui('unsubscribe'), 8000);
    const unsure = await js(`({ step: ${ui('unsubscribe')}?.dataset.step, says: ${ui('unsubscribe')}?.textContent.trim(), button: !!${ui('unsubscribe-confirm')} })`);
    check(s, "an unsubscribe link that isn't one the site mails says so, with no button", unsure.step === 'no-token' && unsure.says === words['problem.invalid_token'] && !unsure.button, unsure);

    await go('/request-invite');
    await until(ui('request-invite-form'), 8000);
    const ask = async (values) => {
        for (const [field, value] of Object.entries(values)) await typeInto(`[data-ui="request-invite-form"] [name="${field}"]`, value);
        await clickOn('[data-ui="request-invite-send"]');
    };
    await from(address());
    await ask({ name: 'Una Friend', email: `web-e2e-asks-${tag}@example.test`, note: 'My choir meets here' });
    await until(ui('form-error'), 8000);
    check(s, 'while joining is open to everyone, asking for an invitation is refused in words, what was typed kept', (await js(`${ui('form-error')}?.textContent.trim()`)) === words['problem.requests_closed'] && (await js(`${q('[data-ui="request-invite-form"] [name=name]')}.value`)) === 'Una Friend', await js(`${ui('form-error')}?.textContent`));
    const joining = await group('invites');
    await api('PUT', '/admin/settings/invites', { ...joining, invite_only: true, requests_enabled: true }, admin.token);
    try {
        await typeInto('[data-ui="request-invite-form"] [name=email]', 'una@friend');
        await clickOn('[data-ui="request-invite-send"]');
        await until(ui('field-error'), 8000);
        const wrong = await js(`({ says: ${ui('field-error')}?.textContent.trim(), focus: document.activeElement?.name, invalid: document.activeElement?.getAttribute('aria-invalid') })`);
        check(s, 'an address that is no address is said under its field, which takes focus', wrong.says === words['problem.invalid_email'] && wrong.focus === 'email' && wrong.invalid === 'true', wrong);
        await typeInto('[data-ui="request-invite-form"] [name=email]', `web-e2e-asks-${tag}@example.test`);
        await clickOn('[data-ui="request-invite-send"]');
        const asked = await until(ui('request-invite-done'), 8000);
        await sleep(300);
        const requests = (await api('GET', '/invites/requests', undefined, admin.token)).items;
        check(s, 'a guest asks for an invitation, and the page says it was sent, focused', asked && (await focused()).includes(words['form.invites.request.done'].slice(0, 20)) && requests.some((r) => r.email === `web-e2e-asks-${tag}@example.test` && r.note === 'My choir meets here'), { focus: await focused(), requests });
    } finally {
        await api('PUT', '/admin/settings/invites', joining, admin.token);
        await from(undefined);
    }

    // ---------- Writing to the site, as a guest and then signed in ----------
    const taking = await group('contact');
    const desk = `web-e2e-desk-${tag}@example.test`;
    await api('PUT', '/admin/settings/contact', { ...taking, email: desk }, admin.token);
    /** The lines of the server's log that say a mail went out about `subject`, to anyone, once there is one. */
    const delivered = async (subject) => {
        const file = process.env.E2E_SERVER_LOG;
        for (let i = 0; file && i < 100; i++) {
            const lines = readFileSync(file, 'utf8')
                .replace(/\u001b\[[0-9;]*m/g, '')
                .split('\n')
                .filter((l) => l.includes('email not sent') && l.includes(subject));
            if (lines.length) return lines;
            await sleep(100);
        }
        return [];
    };
    const field = (name) => q(`[data-ui="contact-form"] [name="${name}"]`);
    const write = async (values) => {
        for (const [name, value] of Object.entries(values)) await typeInto(`[data-ui="contact-form"] [name="${name}"]`, value);
        await clickOn('[data-ui="contact-send"]');
    };
    const values = () => js(`Object.fromEntries(new FormData(${ui('contact-form')}))`);
    try {
        await from(address());
        await go('/contact');
        await until(ui('contact-form'), 8000);
        const blank = await js(`({ heading: document.querySelector('main h1')?.textContent.trim(), labels: ['name', 'email', 'subject', 'body'].map((n) => ${ui('contact-form')}.elements.namedItem(n).labels[0].querySelector('.ui-label').textContent.trim()), fill: ['name', 'email'].map((n) => ${ui('contact-form')}.elements.namedItem(n).autocomplete), values: Object.values(Object.fromEntries(new FormData(${ui('contact-form')}))) })`);
        check(s, "a guest's Contact page has the form under its name, each field labelled, nothing filled in", blank.heading === words['page.contact'] && blank.labels.join('|') === ['name', 'email', 'subject', 'body'].map((n) => words[`form.contact.send.${n}`]).join('|') && blank.fill.join() === 'name,email' && blank.values.join('') === '', blank);
        const typed = { name: 'Una Visitor', email: `web-e2e-writes-${tag}@example.test`, subject: 'Hey', body: 'Short' };
        await write(typed);
        await until(`${q('[data-ui="contact-form"] [data-field="body"]')}`, 8000);
        const refusal = await js(`({ said: [...document.querySelectorAll('[data-ui="contact-form"] [data-ui="field-error"]')].map((e) => [e.dataset.field, e.textContent.trim()]), focus: document.activeElement?.name, described: ['subject', 'body'].every((n) => { const f = ${ui('contact-form')}.elements.namedItem(n); return f.getAttribute('aria-invalid') === 'true' && document.getElementById(f.getAttribute('aria-describedby'))?.dataset.field === n; }), above: !!document.querySelector('[data-ui="contact-form"] [data-ui="form-error"]') })`);
        const kept = await values();
        check(s, 'a message too short says so under each wrong field, the first of them focused, and what was typed stays', refusal.said.map((x) => x.join(':')).join('|') === ['subject', 'body'].map((n) => `${n}:${words['problem.invalid_length']}`).join('|') && refusal.focus === 'subject' && refusal.described && !refusal.above && JSON.stringify(kept) === JSON.stringify(typed), { ...refusal, kept });
        await js(`(() => { const start = document.startViewTransition; window.__swaps = 0; if (start) document.startViewTransition = function (a) { window.__swaps++; return start.call(this, a); }; })()`);
        const subject = `A question ${tag}`;
        await write({ subject, body: 'When does the choir meet?' });
        const sentOne = await until(ui('contact-done'), 8000);
        await sleep(300);
        const mails = await delivered(subject);
        check(
            s,
            'a guest writes to the site: the page says it was sent, focused, as one transition, and one mail with what was written goes to the site alone',
            sentOne && (await focused()).includes(words['form.contact.send.done'].slice(0, 20)) && (await js('window.__swaps')) === 1 && !(await js(`!!${ui('contact-form')}`)) && mails.length === 1 && mails[0].includes('When does the choir meet?') && mails[0].includes(typed.email) && mails[0].includes(`to="${desk}"`),
            { focus: await focused(), swaps: await js('window.__swaps'), mails },
        );

        // Signed in: from the `/me` the app has. The other form of this block, which fills nothing in, says how often a
        // page asks for it anyway.
        await go('/sign-in');
        await until(`document.querySelector('input[name=email]')`, 8000);
        await typeInto('input[name=email]', email);
        await typeInto('input[name=password]', `another long password ${tag}`);
        await key('Enter');
        await until(ui('member-home'), 10000);
        const asks = () => js(`performance.getEntriesByType('resource').filter((r) => new URL(r.name).pathname === '/api/v1/me').length`);
        await go('/request-invite');
        await until(ui('request-invite-form'), 10000);
        const usual = await asks();
        await go('/contact');
        await until(ui('contact-form'), 10000);
        const filled = { ...(await values()), elsewhere: await js(`!!${ui('not-here-yet')}`), asked: await asks() };
        await js(`${field('name')}.focus()`);
        await key('End');
        await typeText(' II');
        await write({ subject: 'Hey', body: 'Is there room for one more?' });
        await until(`${field('subject')}?.getAttribute('aria-invalid') === 'true'`, 8000);
        const edited = await values();
        const again = `Signed in ${tag}`;
        await write({ subject: again });
        const sentTwo = await until(ui('contact-done'), 8000);
        const second = await delivered(again);
        check(
            s,
            "a member finds their name and email filled in, with no request of the form's own, may change them, a refusal leaves the change, and what is sent has it",
            filled.name === name && filled.email === email && !filled.subject && !filled.body && !filled.elsewhere && filled.asked === usual && edited.name === `${name} II` && edited.email === email && sentTwo && second.length === 1 && second[0].includes(`to="${desk}"`) && second[0].includes(`${name} II`) && second[0].includes(email),
            { ...filled, usual, edited, second },
        );
    } finally {
        await api('PUT', '/admin/settings/contact', taking, admin.token);
        await from(undefined);
    }

    // Links without a token.
    await clearSession();
    await go('/reset-password');
    const noReset = await js(`[${ui('form-error')}?.textContent.trim(), ${ui('reset-again')}?.getAttribute('href'), !!document.querySelector('[data-ui="reset-password"] input')]`);
    await go('/verify-email');
    const noVerify = await js(`[${ui('form-error')}?.textContent.trim(), !!${ui('verify-confirm')}, !!${ui('verify-resend')}]`);
    check(s, "a link without its token says it isn't good, with no form", noReset[0] === words['problem.invalid_token'] && noReset[1] === '/forgot-password' && !noReset[2] && noVerify[0] === words['problem.invalid_token'] && !noVerify[1] && !noVerify[2], { noReset, noVerify });
    await clearSession();
}
