// A guest's way into a workspace (pages/entry.tsx, pages/email-code.tsx; docs/workspaces.md, "Coming in without a
// password"), run with the sign-up checks by scripts/e2e.mjs, with its tools (`t`). With codes by email switched on
// for the while: an invitation's link opens a page that says who asks, into which workspace and group, beside the form
// or, on a phone, above it, and asks no password; a wrong code is refused in words about the mail; the mailed one asks
// somebody new their name and lands them in the group, each step a view transition; the used link says it ended and
// signs the guest in again, back in their group; somebody signed in is offered to join by one press; and with codes off
// the link is the sign-up form.
//
// The mail is the server's log, as for scripts/e2e-sign-up.mjs, and each new account comes from an address of its own.

import { randomBytes } from 'node:crypto';
import { readFileSync } from 'node:fs';

export async function entryChecks(t) {
    const { media, viewport, go, js, until, key, typeText, check, ui, send, sleep, clearSession, words, fill, register, verifyEmail, admin, confirmed, api, tag } = t;
    const s = 'sign-up';
    const email = `web-e2e-guest-${tag}@example.test`;
    const settings = async (name) => (await api('GET', '/admin/settings', undefined, admin.token)).find((g) => g.key === name).value;
    /** The newest code mailed to `to`, after `after` of them. */
    const mailed = async (to, after = 0) => {
        for (let i = 0; process.env.E2E_SERVER_LOG && i < 100; i++) {
            const lines = readFileSync(process.env.E2E_SERVER_LOG, 'utf8').replace(/\u001b\[[0-9;]*m/g, '').split('\n');
            const codes = lines.filter((l) => l.includes('email not sent') && l.includes(to)).flatMap((l) => /\\n([0-9A-Z]{4}-[0-9A-Z]{4})\\n/.exec(l)?.[1] ?? []);
            if (codes.length > after) return { code: codes.at(-1), count: codes.length };
            await sleep(100);
        }
        return { code: null, count: 0 };
    };
    const step = (is) => until(`${ui('email-code')}?.dataset.step === ${JSON.stringify(is)}`, 8000);
    /** Types and sends a step's field, once the step before has finished moving: a change made meanwhile is drawn at once. */
    const type = async (name, text) => {
        await until(`!document.documentElement.matches(':active-view-transition')`, 5000);
        await js(`(() => { const i = document.querySelector('[data-ui="email-code"] [name="${name}"]'); i.focus(); i.select(); })()`);
        await typeText(text);
        await key('Enter');
    };
    const path = (link) => new URL(link).pathname + new URL(link).search;
    const error = () => js(`${ui('form-error')}?.textContent.trim()`);

    await confirmed(admin);
    const were = { sign_in: await settings('sign_in'), workspaces: await settings('workspaces') };
    // The workspace's owner is an account of this check's own: a workspace leaves its maker with another profile, which
    // the checks of the shared member's profiles would count.
    const owner = await register('Olga Petrova', 'olga', '10.20.30.40');
    verifyEmail(owner.email);
    try {
        await api('PUT', '/admin/settings/workspaces', { ...were.workspaces, enabled: true }, admin.token);
        const workspace = await api('POST', '/workspaces', { name: `Northwind ${tag}`, display_name: 'Olga Petrova' }, owner.token);
        await api('PUT', '/me/active-profile', { profile_id: workspace.profile_id }, owner.token);
        const room = await api('POST', '/groups', { display_name: 'Spring launch', visibility: 'secret', join_policy: 'invite' }, owner.token);
        const invite = async () => (await api('POST', `/workspaces/${workspace.id}/invitations`, { role: 'guest', group_ids: [room.id] }, owner.token)).link;
        const link = path(await invite());

        await clearSession();
        await go(link);
        const form = await until(ui('sign-up-form'), 8000);
        check(s, "with codes off, a workspace's invitation is taken on the sign-up form", form && !(await js(`!!${ui('entry')}`)), await js('location.href'));

        await api('PUT', '/admin/settings/sign_in', { ...were.sign_in, email_code: true }, admin.token);
        await send('Network.setExtraHTTPHeaders', { headers: { 'X-Forwarded-For': `10.${randomBytes(1)[0]}.${randomBytes(1)[0]}.7` } });
        await go(link);
        await step('email');
        const asks = await js(`({ title: document.querySelector('main h1').textContent.trim(), says: ${ui('entry-asks')}?.textContent.trim(), guest: !!${ui('entry-guest')}, password: !!document.querySelector('main [type=password]'), tab: document.title })`);
        check(s, 'the link says who asks, into what and as what, and asks no password', asks.title === fill('web.entry.title', { workspace: `Northwind ${tag}` }) && asks.says === fill('web.entry.asks_room', { inviter: 'Olga Petrova', room: 'Spring launch' }) && asks.guest && !asks.password && asks.tab.startsWith(asks.title), asks);

        const sides = () => js(`(() => { const [asked, form] = [...${ui('entry-open')}.children].map((e) => e.getBoundingClientRect()); return { beside: form.left >= asked.right - 1 && Math.abs(form.top + form.height / 2 - asked.top - asked.height / 2) < 2, below: form.top >= asked.bottom - 1, fits: document.documentElement.scrollWidth <= innerWidth }; })()`);
        const wide = await sides();
        await viewport(390, 844, true);
        const narrow = await sides();
        await viewport(1280, 800);
        check(s, 'what one is asked into stands beside the form, and above it on a phone', wide.beside && wide.fits && narrow.below && narrow.fits, { wide, narrow });

        const counted = () => js(`(() => { const run = document.startViewTransition?.bind(document); window.__vt = { from: [], broke: [] }; if (run) document.startViewTransition = (u) => { window.__vt.from.push(document.querySelector('[data-ui="email-code"]')?.dataset.step ?? location.pathname); const vt = run(u); vt.ready.catch((e) => e.name === 'InvalidStateError' && window.__vt.broke.push(String(e))); return vt; }; })()`);
        await counted();
        await type('email', email);
        const asked = await step('code');
        const mail = await mailed(email);
        check(s, 'the address is mailed a code, and the code field takes focus', asked && !!mail.code && (await js(`document.activeElement?.name`)) === 'code', mail.count);
        await type('code', 'AAAA-AAAA');
        await until(ui('form-error'), 8000);
        check(s, 'a wrong code is refused in words about the mail', (await error()) === words['problem.invalid_email_code'], await error());
        await type('code', mail.code.replace('-', '').toLowerCase());
        const named = await step('name');
        await type('display_name', 'Maya Lind');
        const inside = await until(`location.pathname === '/groups/${room.id}/threads'`, 10000);
        const steps = await js('window.__vt');
        const maya = await js(`fetch('/api/v1/me').then((r) => r.json()).then((m) => [m.account.email, m.roles, m.profiles.length])`);
        check(s, 'the code, without its dash, asks somebody new their name, and lands them in the group as a guest', named && inside && maya[0] === email && maya[1].includes('workspace_guest') && maya[2] === 1, { path: await js('location.pathname'), maya });
        check(s, 'each step is a view transition that runs, with no name held twice', ['email', 'code'].every((from) => steps.from.filter((f) => f === from).length === 1) && steps.broke.length === 0, steps);

        await clearSession();
        await media({ reduce: true });
        await go(link);
        await step('email');
        await counted();
        check(s, 'a used link says the invitation ended', (await js(`document.querySelector('main h1').textContent.trim()`)) === words['web.entry.ended'], await js('document.title'));
        await type('email', email);
        await step('code');
        const still = await js('window.__vt');
        check(s, 'under reduced motion the steps change with no transition', still.from.length === 0, still);
        await type('code', (await mailed(email, mail.count)).code);
        const again = await until(`location.pathname === '/groups/${room.id}/threads'`, 10000);
        check(s, 'and signs its guest in again by a code, back in their group', again, await js('location.pathname'));

        const second = path(await invite());
        await go(second);
        await until(ui('entry-join'), 8000);
        const joins = await js(`${ui('entry-join')}.textContent.trim()`);
        check(s, 'somebody signed in joins with one press, under their name', joins === fill('web.entry.join_as', { name: 'Maya Lind' }), joins);
    } finally {
        await media();
        await viewport(1280, 800);
        await send('Network.setExtraHTTPHeaders', { headers: {} });
        await api('PUT', '/admin/settings/sign_in', were.sign_in, admin.token);
        await api('PUT', '/admin/settings/workspaces', were.workspaces, admin.token);
        await clearSession();
    }
}
