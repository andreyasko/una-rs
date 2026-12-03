// The sign-up page and the pages its mail and a forgotten password lead to, run by scripts/e2e.mjs with its tools
// (`t`): a guest signs up (a refused field said under it and focused, a taken email said), lands signed in with the
// toast that a link went out, confirms the address from that mail (`/verify-email`), then asks for a reset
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

    const form = await js(`(() => {
        const f = ${ui('sign-up-form')};
        const label = (name) => f.querySelector('[name="' + name + '"]')?.closest('label')?.querySelector('.ui-label')?.textContent.trim() ?? null;
        return {
            title: document.title,
            heading: f.querySelector('h1')?.textContent.trim(),
            fields: [...f.querySelectorAll('input, select, textarea')].map((i) => i.name),
            name: label('display_name'),
            password: label('password'),
            passwordType: f.querySelector('[name=password]')?.type,
            passwordFill: f.querySelector('[name=password]')?.autocomplete,
            required: ['display_name', 'email', 'password'].every((n) => f.querySelector('[name="' + n + '"]')?.required) && !f.querySelector('[name=handle]')?.required,
            notice: [...f.querySelectorAll('[data-ui="signup-notice"] a')].map((a) => [a.getAttribute('href'), a.target]),
            signIn: f.querySelector('[data-ui="sign-in-instead"] a')?.getAttribute('href'),
        };
    })()`);
    check(
        s,
        "the form is identity.register's: the name, a handle, the email and a new password with UNA's words, the site's own fields, the agreement's links in a new tab, and sign-in instead",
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
            form.required &&
            form.notice.length === 2 &&
            form.notice.every(([, target]) => target === '_blank') &&
            form.signIn === '/sign-in',
        form,
    );

    const email = `web-e2e-signup-${tag}@example.test`;
    const name = 'Sam Signup';
    const fillIn = async (values) => {
        for (const [field, value] of Object.entries(values)) await typeInto(`[data-ui="sign-up-form"] [name="${field}"]`, value);
    };

    // A password too short: said under the field, which takes focus; nothing else is lost.
    await from(address());
    await fillIn({ display_name: name, handle: `sam${tag}`, email, password: 'short' });
    await key('Enter');
    await until(`${q('[data-ui="sign-up-form"] [name=password]')}?.getAttribute('aria-invalid') === 'true'`, 8000);
    const short = await js(`(() => {
        const p = ${q('[data-ui="sign-up-form"] [name=password]')};
        const said = document.getElementById(p.getAttribute('aria-describedby')?.split(' ').find((id) => id.endsWith('-error')) ?? '')?.textContent.trim();
        return { said, focused: document.activeElement === p, name: ${q('[data-ui="sign-up-form"] [name=display_name]')}.value, at: location.pathname };
    })()`);
    check(s, 'a refused password is said under its field in its words, which takes focus, and what was typed stays', short.said === words['problem.too_short'] && short.focused && short.name === name && short.at === '/sign-up', short);

    // An email that has an account: said, and nobody is signed in.
    await from(address());
    await fillIn({ email: member.email, password: `a long password ${tag}` });
    await key('Enter');
    await until(ui('form-error'), 8000);
    const taken = await js(`${ui('form-error')}?.textContent.trim()`);
    check(s, 'an email that has an account is said in the problem\'s words, and nobody is signed in', taken === words['problem.email_taken'] && (await me()) === null, taken);

    // The sign-up: signed in here, on to the home, told a link went out.
    const password = `a long password ${tag}`;
    await from(address());
    await fillIn({ email, password });
    await key('Enter');
    const home = await until(`${at('/')} && ${ui('member-home')}`, 15000);
    await until(`document.querySelector('[data-ui="toast"]')`, 5000);
    const toast = await js(`document.querySelector('[data-ui="toast"]')?.textContent ?? ''`);
    const signed = await me();
    check(
        s,
        "a sign-up signs the new member in here and says a link to confirm the address went out",
        home && signed?.account.email === email && toast.includes(words['web.sign_up.done']) && toast.includes(fill('web.sign_up.done.text', { email })),
        { home, who: signed?.account.email, toast },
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
        const field = await js(`[${q('[data-ui="reset-password"] input[name=password]')}?.autocomplete, ${q('[data-ui="reset-password"] .ui-label')}?.textContent.trim()]`);
        await typeInto('[data-ui="reset-password"] input[name=password]', fresh);
        await key('Enter');
        const changed = await until(`${ui('reset-password')}?.dataset.step === 'done'`, 8000);
        check(s, 'a new password is set from the link, and the page leads to sign-in', changed && field[0] === 'new-password' && field[1] === words['form.identity.password.new_password'] && (await js(`${ui('reset-sign-in')}?.getAttribute('href')`)) === '/sign-in', field);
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
