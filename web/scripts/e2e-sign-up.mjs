// The sign-up page and the pages its mail and a forgotten password lead to, run by scripts/e2e.mjs with its tools
// (`t`): a guest signs up on UI SDK's fields (each with an example in it, the password's rule under it and checked as
// it is typed, a too-short one held back before it is sent, the server's refusal said under its field until the field
// is edited, a taken email said, Gender and Birthday picked in the app's select and calendar and sent), lands signed
// in with the toast that a link went out, confirms the address from that mail (`/verify-email`), then asks for a reset
// (`/forgot-password`), sets a new password from the mailed link (`/reset-password`) and signs in with it. Links that
// aren't good say so. The sign-in page leads to sign-up and to the reset.
//
// Mail is the server's log (scripts/e2e-server.sh, E2E_SERVER_LOG). una-rs takes ten sign-ups an hour from one
// address, and the run spends all ten through the API: each sign-up here comes from an address of its own
// (`X-Forwarded-For`, which the run's server reads one hop of), private, so no block list is asked about it.
//
// Words are compared with the catalog the server serves (`t.words`). It starts and ends with no session.

import { randomBytes } from 'node:crypto';
import { readFileSync } from 'node:fs';

export async function signUpChecks(t) {
    const { go, js, until, key, typeText, clickOn, check, ui, send, sleep, clearSession, words, fill, focused, BASE, member, tag, siteName } = t;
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
            select: !!f.querySelector('[data-ui="select-trigger"][role="combobox"]') && !f.querySelector('select'),
            date: !!f.querySelector('[data-ui="date-trigger"]') && f.querySelector('input[type=hidden][name="fields.birthday"]') !== null,
            // A text field, the select, the date and the password are one height (controls.css --field-size).
            heights: [f.querySelector('[name=email]'), f.querySelector('[data-ui="select-trigger"]'), f.querySelector('.ui-date-field'), f.querySelector('.ui-password')].map((e) => e?.getBoundingClientRect().height),
            required: ['display_name', 'email', 'password'].every((n) => f.querySelector('[name="' + n + '"]')?.required) && !f.querySelector('[name=handle]')?.required,
            notice: [...f.querySelectorAll('[data-ui="signup-notice"] a')].map((a) => [a.getAttribute('href'), a.target]),
            signIn: f.querySelector('[data-ui="sign-in-instead"] a')?.getAttribute('href'),
        };
    })()`);
    check(
        s,
        "the form is identity.register's on UI SDK: the name, a handle, the email and a new password with UNA's words and an example in each, the password's rule from the site's setting, the site's own fields in the app's select and date picker, every field one height, the agreement's links in a new tab, and sign-in instead",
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
            form.select &&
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

    // The sign-up, with Gender and Birthday picked: signed in here, on to the home, told a link went out.
    const password = `a long password ${tag}`;
    await from(address());
    await fillIn({ email, password });
    await clickOn('[data-ui="sign-up-form"] [data-ui="select-trigger"]');
    await until(`${ui('select-popup')}?.matches(':popover-open')`, 5000);
    const second = await js(`[...${ui('select-popup')}.querySelectorAll('[role=option]')].findIndex((o) => o.textContent.trim() === ${JSON.stringify(words['list.Sex.2'])})`);
    await clickOn(`[data-ui="select-popup"] [role=option]:nth-child(${second + 1})`);
    await until(`${q('[data-ui="sign-up-form"] [data-ui="select-trigger"]')}.textContent.trim() === ${JSON.stringify(words['list.Sex.2'])}`, 5000);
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
        "a sign-up signs the new member in here, sends the Gender and Birthday picked, and says a link to confirm the address went out",
        home &&
            signed?.account.email === email &&
            toast.includes(words['web.sign_up.done']) &&
            toast.includes(fill('web.sign_up.done.text', { email })) &&
            /^1990-\d\d-\d\d$/.test(birthday) &&
            posted.some((f) => f.field === 'gender' && f.value?.value === '2') &&
            posted.some((f) => f.field === 'birthday' && f.value?.value === birthday),
        { home, who: signed?.account.email, toast, birthday, posted },
    );
    await from(undefined);

    // The mail's link confirms the address after a press.
    const verify = await mailed(email, 'verify-email');
    check(s, 'a mail with a link to confirm the address went out', !!verify?.token, verify);
    if (verify?.token) {
        await go(`/verify-email?token=${verify.token}`);
        await until(ui('verify-confirm'), 8000);
        const before = (await me())?.account.email_verified;
        await clickOn('[data-ui="verify-confirm"]');
        const done = await until(`${ui('verify-email')}?.dataset.step === 'done'`, 8000);
        const after = (await me())?.account;
        check(
            s,
            'the link waits for its button, then confirms the address, the outcome focused',
            done && before === false && after?.email_verified === true && (await focused()).includes(words['web.verify.done']),
            { before, after: after?.email_verified, focus: await focused() },
        );
        await go(`/verify-email?token=${verify.token}`);
        await clickOn('[data-ui="verify-confirm"]');
        await until(ui('form-error'), 8000);
        const spent = await js(`[${ui('form-error')}?.textContent.trim(), !!${ui('verify-resend')}, !!${ui('verify-confirm')}]`);
        check(s, "a spent link says so, and a member signed in may have a new one sent", spent[0] === words['problem.invalid_token'] && spent[1] && !spent[2], spent);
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

    // Links without a token.
    await clearSession();
    await go('/reset-password');
    const noReset = await js(`[${ui('form-error')}?.textContent.trim(), ${ui('reset-again')}?.getAttribute('href'), !!document.querySelector('[data-ui="reset-password"] input')]`);
    await go('/verify-email');
    const noVerify = await js(`[${ui('form-error')}?.textContent.trim(), !!${ui('verify-confirm')}, !!${ui('verify-resend')}]`);
    check(s, "a link without its token says it isn't good, with no form", noReset[0] === words['problem.invalid_token'] && noReset[1] === '/forgot-password' && !noReset[2] && noVerify[0] === words['problem.invalid_token'] && !noVerify[1] && !noVerify[2], { noReset, noVerify });
    await clearSession();
}
