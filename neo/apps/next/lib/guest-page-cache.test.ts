// Run with `node --test apps/next/lib/guest-page-cache.test.ts` from the NEO root (Node 24 strips the types).
import assert from 'node:assert/strict';
import test from 'node:test';
import { CHECKED_FOR_MS, FILL_HEADER, MAX_AGE_MS, createGuestPageCache, guestPageKey, type GuestRequest } from './guest-page-cache.ts';

const TOKEN = 'fill-token';

function request(over: Partial<GuestRequest> & { headers?: Record<string, string> } = {}): GuestRequest {
    const headers: Record<string, string> = { accept: 'text/html,application/xhtml+xml', ...over.headers };
    return {
        method: 'GET',
        pathname: '/',
        search: '',
        cookieNames: [],
        lang: 'en',
        header: (name) => headers[name] ?? null,
        ...over,
    };
}

test('a guest asking for a page gets a key with its language and query', () => {
    assert.equal(guestPageKey(request(), TOKEN), 'en|/home');
    assert.equal(guestPageKey(request({ pathname: '/explore', search: '?utm_source=x&tab=2', lang: 'ru' }), TOKEN), 'ru|/explore?tab=2');
    // A cookie that isn't a session is fine: the language cookie is in the key.
    assert.equal(guestPageKey(request({ cookieNames: ['neo_lang_code'] }), TOKEN), 'en|/home');
});

test('signed-in viewers, client navigations, other requests and pages that act render', () => {
    assert.equal(guestPageKey(request({ cookieNames: ['una_csrf'] }), TOKEN), null);
    // The session cookie alone is still a session.
    assert.equal(guestPageKey(request({ cookieNames: ['una_session'] }), TOKEN), null);
    assert.equal(guestPageKey(request({ headers: { rsc: '1' } }), TOKEN), null);
    assert.equal(guestPageKey(request({ headers: { 'next-router-prefetch': '1' } }), TOKEN), null);
    assert.equal(guestPageKey(request({ headers: { accept: 'application/json' } }), TOKEN), null);
    assert.equal(guestPageKey(request({ method: 'POST' }), TOKEN), null);
    assert.equal(guestPageKey(request({ pathname: '/logout' }), TOKEN), null);
    assert.equal(guestPageKey(request({ pathname: '/oauth/authorize' }), TOKEN), null);
    assert.equal(guestPageKey(request({ pathname: '/caf%C3%A9' }), TOKEN), null);
    assert.equal(guestPageKey(request({ headers: { [FILL_HEADER]: TOKEN } }), TOKEN), null);
    // Only this server's token lets a request through to render.
    assert.equal(guestPageKey(request({ headers: { [FILL_HEADER]: 'guess' } }), TOKEN), 'en|/home');
});

/** una-rs answering with tags it keeps in `tags`, and counting what it was asked. */
function fakeUnaRs(tags: Record<string, string>, bodies: Record<string, unknown> = {}) {
    const asked: string[] = [];
    const fetcher = async (url: string, init?: { headers?: Record<string, string> }) => {
        const path = url.replace('http://una-rs', '');
        asked.push(path);
        const tag = tags[path];
        const wanted = init?.headers?.['if-none-match'];
        const status = !tag ? 404 : wanted === tag ? 304 : 200;
        return response(status, { etag: tag ?? '' }, JSON.stringify(bodies[path] ?? {}));
    };
    return { fetcher, asked };
}

function response(status: number, headers: Record<string, string>, body: string) {
    const h = new Map(Object.entries(headers).filter(([, v]) => v));
    return {
        status,
        headers: { get: (n: string) => h.get(n) ?? null, has: (n: string) => h.has(n) },
        text: async () => body,
        json: async () => JSON.parse(body),
    };
}

const html = (body: string, headers: Record<string, string> = {}) => async () =>
    response(200, { 'content-type': 'text/html; charset=utf-8', ...headers }, body);

function setup(tags: Record<string, string>, bodies: Record<string, unknown> = {}) {
    let clock = 1_000_000;
    const una = fakeUnaRs(tags, bodies);
    const cache = createGuestPageCache({
        unaRsUrl: 'http://una-rs',
        fetcher: una.fetcher,
        pageRequests: (page) => [`/resolve?${page}`, '/menus/main'],
        menuRequest: (name) => `/menus/${name}`,
        now: () => clock,
    });
    return { cache, una, tags, tick: (ms: number) => (clock += ms) };
}

test('a kept page is served while una-rs answers as it did, and dropped once it changes', async () => {
    const t = setup({ '/resolve?home': 'W/"a"', '/menus/main': 'W/"m"' });
    assert.equal(await t.cache.get('en|/home'), null);
    await t.cache.fill('en|/home', html('<p>one</p>', { link: '</a.css>; rel=preload' }));
    const kept = await t.cache.get('en|/home');
    assert.equal(kept?.html, '<p>one</p>');
    assert.equal(kept?.headers.link, '</a.css>; rel=preload');

    // Checked within CHECKED_FOR_MS: una-rs isn't asked again.
    const before = t.una.asked.length;
    await t.cache.get('en|/home');
    assert.equal(t.una.asked.length, before);

    // Later it is, and an unchanged page stays.
    t.tick(CHECKED_FOR_MS + 1);
    assert.equal((await t.cache.get('en|/home'))?.html, '<p>one</p>');
    assert.ok(t.una.asked.length > before);

    // A new post changes the resolved page's tag: the page goes.
    t.tags['/resolve?home'] = 'W/"b"';
    t.tick(CHECKED_FOR_MS + 1);
    assert.equal(await t.cache.get('en|/home'), null);
    assert.equal(t.cache.size(), 0);
});

test('a changed menu drops the page too, and so does age', async () => {
    const t = setup({ '/resolve?home': 'W/"a"', '/menus/main': 'W/"m"' });
    await t.cache.fill('en|/home', html('x'));
    t.tags['/menus/main'] = 'W/"m2"';
    t.tick(CHECKED_FOR_MS + 1);
    assert.equal(await t.cache.get('en|/home'), null);

    await t.cache.fill('en|/home', html('y'));
    t.tick(MAX_AGE_MS + 1);
    assert.equal(await t.cache.get('en|/home'), null);
});

test("the page's submenu is checked as well", async () => {
    const t = setup(
        { '/resolve?explore': 'W/"a"', '/menus/main': 'W/"m"', '/menus/explore': 'W/"e"' },
        { '/resolve?explore': { submenu: 'explore' } },
    );
    await t.cache.fill('en|/explore', html('tabs'));
    t.tags['/menus/explore'] = 'W/"e2"';
    t.tick(CHECKED_FOR_MS + 1);
    assert.equal(await t.cache.get('en|/explore'), null);
});

test('only plain 200 HTML without cookies is kept', async () => {
    const t = setup({ '/resolve?home': 'W/"a"', '/menus/main': 'W/"m"' });
    await t.cache.fill('en|/home', html('x', { 'set-cookie': 'a=b' }));
    assert.equal(t.cache.size(), 0);
    await t.cache.fill('en|/home', async () => response(404, { 'content-type': 'text/html' }, 'missing'));
    assert.equal(t.cache.size(), 0);
    await t.cache.fill('en|/home', async () => response(200, { 'content-type': 'application/json' }, '{}'));
    assert.equal(t.cache.size(), 0);
});

test('nothing is kept when una-rs gives no tag, or fails', async () => {
    const t = setup({ '/menus/main': 'W/"m"' });
    await t.cache.fill('en|/home', html('x'));
    assert.equal(t.cache.size(), 0);

    const down = createGuestPageCache({
        unaRsUrl: 'http://una-rs',
        fetcher: async () => { throw new Error('down'); },
        pageRequests: () => ['/resolve'],
        menuRequest: (n) => n,
    });
    await down.fill('en|/home', html('x'));
    assert.equal(down.size(), 0);
});

test('one fill per page at a time', async () => {
    const t = setup({ '/resolve?home': 'W/"a"', '/menus/main': 'W/"m"' });
    let renders = 0;
    const render = async () => { renders++; return response(200, { 'content-type': 'text/html' }, 'x'); };
    await Promise.all([t.cache.fill('en|/home', render), t.cache.fill('en|/home', render)]);
    assert.equal(renders, 1);
});
