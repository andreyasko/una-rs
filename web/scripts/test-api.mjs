// The API client (src/app/api.ts, and send.ts for writes) against a fake una-rs: Node runs the
// TypeScript file as it is (type stripping), with `fetch` and the few DOM
// names it reads stubbed here.
//
// - Two writes refused `403 confirmation_required` at once open one
//   confirmation, and both are sent again, each with its own key, the one
//   it was refused under (una-rs keeps no such refusal).
// - Writes whose body is a secret (`/me/confirm`, the password, two-factor)
//   carry no Idempotency-Key, and aren't sent again when nothing answered;
//   neither are `/auth/` writes (a one-time code is spent by the first),
//   nor a provider sign-in's callback answered `503 provider_unavailable`.
// - A keyed write that got no answer is sent again with the same key.
// - `403 csrf_failed` calls the hook that asks `/me` again.
//
//   node scripts/test-api.mjs

import { registerHooks } from 'node:module';

// The sources import each other without an extension, as Vite resolves them.
registerHooks({
    resolve(specifier, context, next) {
        if (/^\.\.?\//.test(specifier) && !/\.[cm]?[jt]sx?$/.test(specifier)) {
            try {
                return next(`${specifier}.ts`, context);
            } catch {
                // Not a .ts file: as it is.
            }
        }
        return next(specifier, context);
    },
});

globalThis.HTMLElement ??= class {};
globalThis.document = { cookie: 'una_csrf=token-1', activeElement: null };

const api = { ...(await import('../src/app/api.ts')), ...(await import('../src/app/send.ts')) };

let failed = 0;
function expect(name, ok, observed) {
    if (!ok) failed += 1;
    console.log(`${ok ? 'PASS' : 'FAIL'}  ${name}${ok ? '' : `: ${JSON.stringify(observed)}`}`);
}

/** What the fake server saw, and how it answers: `answer(request)` returns a Response, or throws for no answer. */
let seen = [];
let answer = () => new Response(null, { status: 204 });
globalThis.fetch = async (url, init = {}) => {
    const request = { url: String(url), method: init.method ?? 'GET', headers: { ...(init.headers ?? {}) }, body: init.body };
    seen.push(request);
    return answer(request);
};
const problem = (status, code) => new Response(JSON.stringify({ code }), { status, headers: { 'content-type': 'application/problem+json' } });
const json = (body) => new Response(JSON.stringify(body), { status: 200, headers: { 'content-type': 'application/json' } });

// ---------- A taken handle names its field, which the answer doesn't ----------
{
    const taken = new api.Problem(409, 'handle_taken');
    expect('a taken handle is an error of the handle field', taken.errors.length === 1 && taken.errors[0].field === 'handle' && taken.errors[0].code === 'handle_taken', taken.errors);
    expect('another conflict names no field', new api.Problem(409, 'group_limit').errors.length === 0);
}

// ---------- Two writes refused at once: one confirmation, both sent again ----------
{
    seen = [];
    let confirmed = false;
    answer = (r) => {
        if (!confirmed) return problem(403, 'confirmation_required');
        return json({ ok: r.body });
    };
    let asked = 0;
    let release;
    api.onConfirmationRequired(() => {
        asked += 1;
        return new Promise((resolve) => (release = resolve));
    });
    const a = api.send('PUT', '/admin/settings/site', { name: 'A' });
    const b = api.send('PUT', '/admin/settings/site', { name: 'B' });
    // Both refusals in, the dialog open: the person confirms.
    while (seen.length < 2) await new Promise((r) => setTimeout(r, 5));
    await new Promise((r) => setTimeout(r, 20));
    confirmed = true;
    release(true);
    const results = await Promise.race([Promise.all([a, b]), new Promise((r) => setTimeout(() => r('timed out'), 2000))]);
    expect('two writes refused at once ask once', asked === 1, { asked });
    expect('both are sent again and both settle', Array.isArray(results) && results[0].ok.includes('"A"') && results[1].ok.includes('"B"'), results);
    const keys = seen.map((r) => r.headers['idempotency-key']);
    const byName = (name) => seen.filter((r) => r.body.includes(`"${name}"`)).map((r) => r.headers['idempotency-key']);
    const [ka, kb] = [byName('A'), byName('B')];
    expect('four requests: each write sent again under the key it was refused under, the two keys apart', seen.length === 4 && keys.every(Boolean) && ka.length === 2 && ka[0] === ka[1] && kb.length === 2 && kb[0] === kb[1] && ka[0] !== kb[0], keys);

    // Asked again afterwards: a new confirmation, not the settled one.
    confirmed = false;
    seen = [];
    const c = api.send('PUT', '/admin/settings/site', { name: 'C' });
    while (seen.length < 1) await new Promise((r) => setTimeout(r, 5));
    await new Promise((r) => setTimeout(r, 20));
    confirmed = true;
    release(true);
    await c;
    expect('a later refusal asks again', asked === 2, { asked });

    // Given up: every waiting write fails, marked dismissed.
    confirmed = false;
    seen = [];
    const d = api.send('PUT', '/admin/settings/site', { name: 'D' }).catch((e) => e);
    const e = api.send('PUT', '/admin/settings/site', { name: 'E' }).catch((e) => e);
    while (seen.length < 2) await new Promise((r) => setTimeout(r, 5));
    await new Promise((r) => setTimeout(r, 20));
    release(false);
    const gaveUp = await Promise.all([d, e]);
    expect('closing the dialog fails both writes, dismissed', gaveUp.every((x) => x instanceof api.Problem && x.dismissed && x.code === 'confirmation_required') && seen.length === 2, gaveUp);
}

// ---------- Secrets get no key and aren't sent twice ----------
for (const [method, path] of [
    ['POST', '/me/confirm'],
    ['POST', '/me/password'],
    ['POST', '/me/email'],
    ['POST', '/me/delete'],
    ['POST', '/me/2fa/totp/confirm'],
    ['POST', '/auth/2fa/verify'],
    ['POST', '/admin/agents/providers'],
    ['PATCH', '/admin/agents/providers/123'],
    ['POST', '/admin/agents/123/webhook-key'],
]) {
    seen = [];
    answer = () => {
        throw new TypeError('Failed to fetch');
    };
    const e = await api.send(method, path, { password: 'p', code: '123456' }).catch((x) => x);
    expect(`${method} ${path}: no Idempotency-Key, and not sent again when nothing answered`, seen.length === 1 && !seen[0].headers['idempotency-key'] && e instanceof api.Problem && e.code === 'network', { requests: seen.length, key: seen[0]?.headers['idempotency-key'] });
}

// ---------- A callback's own 503 isn't sent again: its state is spent ----------
{
    seen = [];
    answer = () => new Response(JSON.stringify({ code: 'provider_unavailable' }), { status: 503, headers: { 'content-type': 'application/problem+json', 'retry-after': '1' } });
    const e = await api.send('POST', '/auth/external/idp/callback', { code: 'c', state: 's', flow: 'f' }).catch((x) => x);
    expect('503 provider_unavailable with Retry-After is sent once', seen.length === 1 && !seen[0].headers['idempotency-key'] && e instanceof api.Problem && e.code === 'provider_unavailable', { requests: seen.length, code: e?.code });
}

// ---------- A keyed write nothing answered goes again with its key ----------
{
    seen = [];
    let n = 0;
    answer = () => {
        n += 1;
        if (n === 1) throw new TypeError('Failed to fetch');
        return new Response(null, { status: 204 });
    };
    await api.send('PATCH', '/me', { locale: 'en' });
    expect('a keyed write with no answer is sent again with the same key', seen.length === 2 && seen[0].headers['idempotency-key'] && seen[0].headers['idempotency-key'] === seen[1].headers['idempotency-key'], seen.map((r) => r.headers['idempotency-key']));
    expect('it carries the CSRF token from the una_csrf cookie', seen[0].headers['x-csrf-token'] === 'token-1', seen[0].headers);
}

// ---------- csrf_failed asks who is signed in now ----------
{
    let heard = 0;
    api.onCsrfFailed(() => (heard += 1));
    seen = [];
    answer = () => problem(403, 'csrf_failed');
    const e = await api.send('PATCH', '/me', { locale: 'en' }).catch((x) => x);
    expect('403 csrf_failed calls the hook once and is not sent again', heard === 1 && seen.length === 1 && e.code === 'csrf_failed', { heard, requests: seen.length });
}

if (failed > 0) {
    console.error(`${failed} API client check(s) failed`);
    process.exit(1);
}
