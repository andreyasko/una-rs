// The sync worker's rules for many tabs on one socket (src/sync/hub.ts, docs/web-offline.md, "The worker"): what
// the socket is told as tabs hold, let go, join again and go, and which heads it is told. Also reads the sources
// for what a review would ask: the worker's script imports nothing of the app but the socket and the hub, and the
// worker never starts for a guest (realtime.ts, which starts it, loads for members alone).
//
//   node scripts/test-sync.mjs

import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { Hub, newer } from '../src/sync/hub.ts';
import { queueable } from '../src/sync/writes.ts';
import { entriesOf, stateOf, unsent } from '../src/app/outbox-model.ts';

let passed = 0;
function test(name, run) {
    try {
        run();
        passed++;
    } catch (e) {
        console.error(`FAIL  ${name}\n${e.stack ?? e}`);
        process.exitCode = 1;
    }
}

const a = (id, version = 'v1') => ({ type: 'activity', id, version });
const c = (id, version = 'v1') => ({ type: 'conversation', id, version });
const ids = (list) => list.map((h) => `${h.type}:${h.id}@${h.version}`).sort();

test('ids are compared as the server orders them', () => {
    assert.ok(newer('10', '9'));
    assert.ok(newer('21', '20'));
    assert.ok(!newer('20', '20'));
    assert.ok(!newer('9', '10'));
});

test('an entity two tabs hold is told once, and let go when the last one does', () => {
    const hub = new Hub();
    assert.deepEqual(ids(hub.join('A', [a('1'), c('5')], {}).hold), ['activity:1@v1', 'conversation:5@v1']);
    const b = hub.join('B', [a('1'), a('2')], {});
    assert.deepEqual(ids(b.hold), ['activity:2@v1'], 'only what is new to the socket');
    assert.deepEqual(hub.change('A', [], [a('1')]).release, [], 'B still holds 1');
    assert.deepEqual(ids(hub.change('B', [], [a('1')]).release), ['activity:1@v1']);
    assert.deepEqual(ids(hub.holds()), ['activity:2@v1', 'conversation:5@v1']);
});

test('a tab holding at another version tells the socket that one', () => {
    const hub = new Hub();
    hub.join('A', [a('1', 'old')], {});
    assert.deepEqual(ids(hub.join('B', [a('1', 'new')], {}).hold), ['activity:1@new']);
    assert.deepEqual(hub.join('C', [a('1', 'new')], {}).hold, [], 'the same version again: nothing');
    assert.deepEqual(ids(hub.holds()), ['activity:1@new']);
});

test('a tab joining again says its whole state: what it dropped meanwhile is let go', () => {
    const hub = new Hub();
    hub.join('A', [a('1'), a('2')], {});
    hub.join('B', [a('2')], {});
    const again = hub.join('A', [a('2'), a('3')], {});
    assert.deepEqual(ids(again.release), ['activity:1@v1']);
    assert.deepEqual(ids(again.hold), ['activity:3@v1']);
});

test('a tab that goes lets go of what only it held', () => {
    const hub = new Hub();
    hub.join('A', [a('1'), a('2')], {});
    hub.join('B', [a('2')], {});
    assert.deepEqual(ids(hub.leave('A').release), ['activity:1@v1']);
    assert.equal(hub.size, 1);
    assert.deepEqual(hub.leave('A').release, [], 'twice: nothing');
    assert.deepEqual(hub.change('A', [a('9')], []).hold, [], 'a tab that never joined is ignored until it does');
});

test('a held entity changes version everywhere, and one gone is let go by every tab without a release', () => {
    const hub = new Hub();
    hub.join('A', [a('1'), a('2')], {});
    hub.join('B', [a('1')], {});
    hub.changed([{ type: 'activity', id: '1', version: 'v2' }, { type: 'activity', id: '2', gone: true }, { type: 'activity', id: '7', version: 'x' }]);
    assert.deepEqual(ids(hub.holds()), ['activity:1@v2']);
    assert.deepEqual(hub.leave('A').release, [], 'B holds 1; 2 the server dropped');
    assert.deepEqual(ids(hub.leave('B').release), ['activity:1@v2']);
});

test("a list's head is the oldest a tab shows, told when a tab shows it from further down", () => {
    const hub = new Hub();
    assert.deepEqual(hub.join('A', [], { home: '30' }).heads, { home: '30' });
    assert.equal(hub.join('B', [], { home: '40' }).heads, null, 'a newer head: the socket already answers above 30');
    assert.deepEqual(hub.join('C', [], { home: '20' }).heads, { home: '20' }, 'an older one: the server answers what C lacks');
    assert.deepEqual(hub.hello().heads, { home: '20' });
    assert.equal(hub.change('B', [], [], { home: '45' }).heads, null);
});

test('list entries move the heads of the tabs that show the list, and what the socket was told', () => {
    const hub = new Hub();
    hub.join('A', [], { home: '30' });
    hub.join('B', [], {});
    hub.listed({ home: { entries: [{ id: '50' }, { id: '45' }] }, notifications: { entries: [] } });
    assert.deepEqual(hub.heads(), { home: '50' }, 'B shows no home');
    assert.equal(hub.join('C', [], { home: '50' }).heads, null, 'told already');
    assert.deepEqual(hub.join('D', [], { home: '42' }).heads, { home: '42' });
});

// ---------- What a review would ask ----------
const source = (path) => readFileSync(fileURLToPath(new URL(`../src/${path}`, import.meta.url)), 'utf8');
test("the worker's script imports only the socket, the hub, the protocol and the outbox's sender", () => {
    const imports = [...source('sync/worker.ts').matchAll(/^import .* from '([^']+)';$/gm)].map((m) => m[1]);
    assert.deepEqual(imports.sort(), ['../app/socket', './hub', './protocol', './pump']);
    for (const file of ['app/socket.ts', 'sync/hub.ts', 'sync/protocol.ts', 'sync/writes.ts']) {
        const own = [...source(file).matchAll(/^import (?!type).* from '([^']+)';$/gm)].map((m) => m[1]);
        assert.deepEqual(own, [], `${file} imports ${own.join(', ')}`);
    }
    const pump = [...source('sync/pump.ts').matchAll(/^import (?!type).* from '([^']+)';$/gm)].map((m) => m[1]);
    assert.deepEqual(pump, ['./writes'], 'the sender imports the rules alone');
});

// ---------- The outbox (docs/web-offline.md, "The outbox") ----------
test('only the writes a member makes most and that make sense offline queue, each with its slot', () => {
    assert.deepEqual(queueable('POST', '/feed-posts', '{"body_html":"<p>x</p>"}'), { kind: 'post', slot: null, target: null });
    assert.deepEqual(queueable('POST', '/content/12/comments', '{}'), { kind: 'comment', slot: null, target: '12' });
    assert.deepEqual(queueable('PUT', '/content/12/reaction', '{"kind":"like"}'), { kind: 'reaction', slot: 'reaction:12', target: '12' });
    assert.deepEqual(queueable('DELETE', '/content/12/reaction', undefined), { kind: 'reaction', slot: 'reaction:12', target: '12' });
    assert.deepEqual(queueable('POST', '/conversations/7/messages', '{}'), { kind: 'message', slot: null, target: '7' });
    assert.deepEqual(queueable('POST', '/profiles/3/follow', undefined), { kind: 'follow', slot: 'follow:3', target: '3' });
    assert.deepEqual(queueable('POST', '/notifications/read', '{"ids":["1","2"]}'), { kind: 'read', slot: null, target: null });
    // "All" would mark ones the member never saw by the time it went.
    assert.equal(queueable('POST', '/notifications/read', '{}'), null);
    assert.equal(queueable('POST', '/notifications/read', '{"ids":[]}'), null);
    for (const [method, path] of [
        ['PATCH', '/feed-posts/1'],
        ['DELETE', '/feed-posts/1'],
        ['POST', '/content/1/report'],
        ['PUT', '/content/1/favorite'],
        ['POST', '/activities/1/repost'],
        ['POST', '/me/confirm'],
        ['POST', '/auth/login'],
        ['POST', '/conversations'],
        ['POST', '/profiles/3/block'],
        ['POST', '/profiles/3/friend'],
        ['PATCH', '/messages/1'],
        ['POST', '/uploads'],
        ['POST', '/content/1/x/comments'],
    ])
        assert.equal(queueable(method, path, '{}'), null, `${method} ${path}`);
});

const out = (over) => ({ seq: 1, key: 'k', method: 'POST', path: '/conversations/7/messages', body: '{"text":"hi"}', slot: null, meta: '{"text":"hi"}', state: 'pending', attempts: 0, created_at: 5, status: null, code: null, sending: false, ...over });
test('a queued write is shown as sending, waiting, waiting for sign-in, refused, unsure or expired', () => {
    assert.equal(stateOf(out({ sending: true }), null), 'sending');
    assert.equal(stateOf(out({}), null), 'sending', 'never tried, online: about to go');
    assert.equal(stateOf(out({}), 'offline'), 'waiting');
    assert.equal(stateOf(out({ attempts: 1, status: 0 }), null), 'waiting', 'nothing answered: it goes again by itself');
    assert.equal(stateOf(out({ state: 'waiting_sign_in' }), null), 'sign_in');
    assert.equal(stateOf(out({}), 'sign_in'), 'sign_in');
    for (const state of ['refused', 'unsure', 'expired', 'void']) assert.equal(stateOf(out({ state, sending: false }), 'offline'), state);
});
test('entries carry what the page kept to draw them, and only writes the outbox takes', () => {
    const [e, ...rest] = entriesOf([out({}), out({ seq: 2, key: 'x', path: '/admin/anything' })], 'offline', queueable);
    assert.equal(rest.length, 0, 'a write of another build that the rules refuse is not drawn');
    assert.deepEqual([e.kind, e.target, e.state, e.meta.text, e.body.text, e.at], ['message', '7', 'waiting', 'hi', 'hi', 5]);
    // What signing out would lose: all but the refused.
    assert.equal(unsent(entriesOf([out({}), out({ seq: 3, key: 'r', state: 'refused' }), out({ seq: 4, key: 'u', state: 'unsure' })], null, queueable)).length, 2);
});
test('pages write through `queue`, and the composer, the thread, a reaction, a message, notifications and following use it', () => {
    for (const [file, pattern] of [
        ['compose/composer.tsx', /queue<Activity>\(\s*'POST',\s*'\/feed-posts'/],
        ['social/thread.tsx', /queue<Comment>\('POST', path/],
        ['social/actions.tsx', /queue\(kind === null \? 'DELETE' : 'PUT', reactionPath/],
        ['messages/api.ts', /queue<Message>\('POST', `\/conversations\/\$\{id\(c\)\}\/messages`/],
        ['notifications/store.ts', /queue\('POST', '\/notifications\/read', \{ ids \}\)/],
        ['profiles/api.ts', /queue\(r\.method, path\)/],
    ])
        assert.match(source(file), pattern, file);
    // The worker checks the rules again before it keeps a write, and sends it with the token of the /me it asked.
    const pump = source('sync/pump.ts');
    assert.match(pump, /const rule = queueable\(write\.method, write\.path, write\.body\);\s*if \(!rule\) return \{ ok: false/);
    assert.match(pump, /this\.token = now\.csrf_token;/);
    assert.match(pump, /now\.account\?\.id !== this\.who\.account \|\| now\.active_profile_id !== this\.who\.profile/);
    // A write the tab sent itself after waiting for a join (QUEUE_MS) is never handed to a worker that comes later.
    assert.match(source('app/shared.ts'), /const timer = setTimeout\(\(\) => \{\s*writes\.delete\(n\);\s*unjoined\.delete\(go\);\s*resolve\(\{ ok: false \}\);/);
    // Nothing answering (the server down, the browser online) is said as waiting, not as on its way.
    assert.match(pump, /if \(!navigator\.onLine \|\| this\.unreachable\) return 'offline';/);
    // Signing out and switching profile ask first while writes wait.
    const auth = source('app/auth.ts');
    assert.match(auth, /export async function signOut\(\): Promise<void> \{\s*await mayLeave\('sign_out'\);/);
    assert.match(auth, /export async function switchProfile\(id: string\): Promise<void> \{\s*await mayLeave\('switch'\);/);
});
test('only realtime.ts starts the shared stream, and the frame loads it for a profile alone', () => {
    const frame = source('frame/frame.tsx');
    assert.match(frame, /if \(!profile && !realtime\) \{[\s\S]*?sessionGone\(\)[\s\S]*?return;\s*\}\s*realtime \?\?= patient\(\(\) => import\('\.\.\/app\/realtime'\)\)\(\);/s);
    assert.match(source('app/realtime.ts'), /joinShared\(/);
    const importers = readdirSync(fileURLToPath(new URL('../src/', import.meta.url)), { recursive: true })
        .filter((f) => /\.tsx?$/.test(f) && /^import (?!type ).*from '\.{1,2}\/(app\/)?shared'/m.test(source(f)))
        .map((f) => f.replace(/\\/g, '/'));
    assert.deepEqual(importers, ['app/realtime.ts']);
});

// ---------- Opening offline (docs/web-offline.md, stage 5.2) ----------
// The modules below import their neighbours without extensions, as Vite does: Node is told to try `.ts`.
const { registerHooks } = await import('node:module');
registerHooks({
    resolve(specifier, context, next) {
        try {
            return next(specifier, context);
        } catch (e) {
            if (specifier.startsWith('.') && !/\.[a-z]+$/.test(specifier)) return next(`${specifier}.ts`, context);
            throw e;
        }
    },
});
const sw = await import('../src/sync/sw-rules.ts');
const stored = await import('../src/app/stored.ts');
const ORIGIN = 'https://una.example';
const req = (path, mode = 'cors', method = 'GET', origin = ORIGIN) => ({ method, mode, url: `${origin}${path}` });
const SHELL = (routes) => `<!doctype html><html><head></head><body><div id="app"></div><script type="application/json" id="una-web">${JSON.stringify({ member_routes: routes, neo_url: '' })}</script></body></html>`;
const headers = (h = {}) => ({ get: (n) => h[n.toLowerCase()] ?? null });

test('the service worker answers pages, hashed files and the sync worker’s script, and never the API', () => {
    assert.equal(sw.plan(req('/', 'navigate'), ORIGIN), 'page');
    assert.equal(sw.plan(req('/notifications?x=1', 'navigate'), ORIGIN), 'page');
    assert.equal(sw.plan(req('/assets/app-1.js'), ORIGIN), 'asset');
    assert.equal(sw.plan(req('/sync-worker.js'), ORIGIN), 'worker');
    for (const [r, why] of [
        [req('/api/v1/me'), 'the API'],
        [req('/api/v1/layout/resolve?path=/'), 'a resolved page'],
        [req('/api', 'navigate'), 'the API, even navigated to'],
        [req('/docs/x', 'navigate'), 'the reference'],
        [req('/healthz'), 'a probe'],
        [req('/assets/app-1.js?evil=1'), 'a hashed file with a query'],
        [req('/assets/a/b.js'), 'deeper than a hashed file'],
        [req('/sw.js'), 'its own script'],
        [req('/app-shell'), 'the shell asked for by a page'],
        [req('/assets/app-1.js', 'cors', 'POST'), 'a write'],
        [req('/', 'navigate', 'POST'), 'a form sent'],
        [req('/assets/app-1.js', 'cors', 'GET', 'https://cdn.example'), 'another origin'],
    ])
        assert.equal(sw.plan(r, ORIGIN), null, why);
});

test('offline, only the pages the store keeps are drawn from the kept shell (and its views since 5.4), and only where the gate answers them', () => {
    const routes = ['/', '/notifications', '/messages', '/messages/{id}', '/settings/security', '/confirm', '/people/{id}'];
    const kept = [...routes, '/feed-posts/{id}', '/groups/{id}', '/settings/{section}', '/studio/{page}'];
    for (const path of ['/', '/notifications', '/messages', '/messages/']) assert.ok(sw.offlinePage(path, SHELL(routes)), path);
    // Since 5.4, the pages the store keeps as views: an item's, a profile's, a group's, a conversation.
    for (const path of ['/messages/12', '/people/3', '/feed-posts/41', '/groups/7']) assert.ok(sw.offlinePage(path, SHELL(kept)), path);
    for (const path of ['/sign-in', '/studio', '/studio/pages', '/settings/security', '/settings', '/confirm', '/auth/callback/x', '/recover-account', '/settings/12', '/studio/3', '/people/x', '/people/3/about', '/feed-posts/41'])
        assert.ok(!sw.offlinePage(path, SHELL(path === '/feed-posts/41' ? routes : kept)), path);
    assert.ok(!sw.offlinePage('/notifications', SHELL(['/'])), 'a gate that leaves it out');
    assert.ok(!sw.offlinePage('/', '<html>no gate</html>'), 'a shell with no gate list draws nothing');
    assert.deepEqual(sw.gateRoutes(SHELL(['/'])), ['/']);
});

test('the service worker keeps only the bare shell and answers nobody marked as theirs', () => {
    const ok = { status: 200, type: 'basic', headers: headers({ 'cache-control': 'no-cache' }) };
    assert.ok(sw.bareShell(ok, SHELL(['/'])));
    assert.ok(!sw.bareShell(ok, SHELL(['/']).replace('</body>', '<script type="application/json" id="una-first">{}</script></body>')), "a member's first answers");
    assert.ok(!sw.bareShell(ok, SHELL(['/']).replace('</body>', '<script type="application/json" id="una-page">{}</script></body>')), "a guests' page");
    assert.ok(!sw.bareShell({ ...ok, headers: headers({ 'cache-control': 'private, no-store' }) }, SHELL(['/'])), 'private');
    assert.ok(!sw.bareShell(ok, '<html></html>'), 'not the app’s shell');
    assert.ok(sw.cacheable({ status: 200, type: 'basic', headers: headers({ 'cache-control': 'public, max-age=31536000, immutable' }) }));
    for (const bad of [{ status: 404 }, { status: 206 }, { type: 'opaque' }, { type: 'cors' }, { headers: headers({ 'cache-control': 'no-store' }) }, { headers: headers({ 'cache-control': 'private' }) }])
        assert.ok(!sw.cacheable({ ...ok, ...bad }), JSON.stringify(bad));
    assert.deepEqual(sw.staleCaches(['una-app-a', 'una-app-b', 'other'], 'una-app-b'), ['una-app-a']);
});

const activity = (id, version = `v${id}`) => ({ id, version, object: { id: `i${id}` } });
const homePage = (items) => ({
    uri: '/',
    layout: 'sidebar_right',
    params: {},
    cells: [
        { name: 'main', blocks: [{ kind: 'timeline.post', data: { context_id: null } }, { kind: 'timeline.home', endpoint: '/feeds/home', data: { items, next_cursor: 'c2' } }] },
        { name: 'side', blocks: [{ kind: 'timeline.public', data: { items: [activity('9')] } }] },
    ],
});

test('the home is kept as its page without its feed, and its feed on the store’s list', () => {
    const split = stored.splitHome(homePage([activity('30'), activity('20')]));
    assert.deepEqual(split.items.map((e) => [e.type, e.id, e.version]), [['activity', '30', 'v30'], ['activity', '20', 'v20']]);
    const feed = split.page.cells[0].blocks[1].data;
    assert.deepEqual(feed, { items: [], next_cursor: 'c2' }, 'the cursor kept, the items not');
    assert.equal(split.page.cells[1].blocks[0].data.items.length, 1, 'another feed is the page’s');
    assert.equal(stored.splitHome({ ...homePage([]), cells: [] }), null, 'a page with no home feed');
});

test('drawn from the store, the home has the list in its feed, every entity held at no version', () => {
    const page = stored.joinHome(stored.splitHome(homePage([activity('30')])).page, [
        { type: 'activity', id: '40', version: 'v40', data: activity('40') },
        { type: 'activity', id: '30', version: 'v30', data: activity('30') },
    ]);
    const feed = page.cells[0].blocks[1].data;
    assert.deepEqual(feed.items.map((a) => [a.id, a.version]), [['40', ''], ['30', '']]);
    assert.equal(feed.next_cursor, 'c2');
    assert.deepEqual(stored.unversioned([{ type: 'conversation', id: '1', version: 'x', data: { id: '1', version: 'x', title: 't' } }]), [{ id: '1', version: '', title: 't' }]);
    assert.deepEqual(stored.unversioned(null), []);
});

test('a kept store is drawn only for whom it was kept, with what the frame needs, and not past a month', () => {
    const now = Date.UTC(2026, 10, 26);
    const kit = { me: { account: { id: 'a1', locale: 'en' }, active_profile_id: 'p1' }, catalog: {}, navigation: {}, languages: {}, saved: { at: now - 1000 } };
    const who = { account: 'a1', profile: 'p1' };
    assert.ok(stored.drawable(kit, who, now));
    assert.ok(!stored.drawable(kit, { account: 'a2', profile: 'p1' }, now), 'another account');
    assert.ok(!stored.drawable(kit, { account: 'a1', profile: 'p2' }, now), 'another profile');
    assert.ok(!stored.drawable({ ...kit, catalog: null }, who, now), 'no words');
    assert.ok(!stored.drawable({ ...kit, saved: null }, who, now), 'never saved');
    assert.ok(!stored.drawable({ ...kit, saved: { at: now - stored.MAX_AGE_MS - 1 } }, who, now), 'over a month old');
    assert.ok(!stored.drawable(null, who, now));
});

test('what is anyone’s is never in the service worker: it caches through its rules alone and reads no API', () => {
    const code = source('sync/sw.ts');
    assert.doesNotMatch(code, /\/api\//, 'no API path');
    assert.equal([...code.matchAll(/cache\.put\(/g)].length, [...code.matchAll(/(cacheable|bareShell)\(/g)].length, 'every put after a check');
    assert.match(code, /fetch\(SHELL, \{ credentials: 'omit'/, 'the shell without cookies');
    // Its imports: the rules, and through them the gate's matcher.
    assert.deepEqual([...code.matchAll(/^import .* from '([^']+)';$/gm)].map((m) => m[1]), ['./sw-rules']);
    assert.deepEqual([...source('sync/sw-rules.ts').matchAll(/^import .* from '([^']+)';$/gm)].map((m) => m[1]), ['../app/gate']);
});

test('the first load has nothing of opening offline but a lazy import, and a guest registers no service worker', () => {
    const main = source('main.tsx');
    assert.match(main, /import\('\.\/app\/offline'\)/);
    // Only when nothing answered: an answer (a 5xx, a 429) is the network's, and an online member sees no store.
    assert.match(main, /unanswered = !\(e instanceof Problem\) \|\| e\.status === 0/);
    assert.match(main, /m === undefined && unanswered && recall\('una\.offline'\)/);
    for (const lazy of ['offline', 'local', 'kept', 'stored', 'realtime']) assert.doesNotMatch(main, new RegExp(`from '\\./app/${lazy}'`), lazy);
    const registers = readdirSync(fileURLToPath(new URL('../src/', import.meta.url)), { recursive: true })
        .filter((f) => /\.tsx?$/.test(f) && /(?<!function )registerServiceWorker\(\)/.test(source(f)))
        .map((f) => f.replace(/\\/g, '/'));
    assert.deepEqual(registers.sort(), ['app/realtime.ts'], 'registered by the member stream alone');
    assert.match(source('app/realtime.ts'), /if \(capable\(\)\) \{[\s\S]*afterPaint\(\(\) => !stopped && registerServiceWorker\(\)\);[\s\S]*\} else ownSocket\(\);/);
});


// ---------- Pages from the store (docs/web-offline.md, stage 5.4) ----------
const views = await import('../src/member/views-model.ts');
const block = (kind, data, extra = {}) => ({ id: kind, kind, data, ...extra });
const pageOf = (uri, id, blocks) => ({ uri, params: id ? { id } : {}, layout: 'single', cells: [{ name: 'main', blocks }] });

test('an item’s, a profile’s and a group’s page are kept as views, named by what they are about', () => {
    assert.equal(views.subjectOf(pageOf('/feed-posts/{id}', '41', [block('timeline.feed_post', { id: '9' })])), '41');
    assert.equal(views.subjectOf(pageOf('/posts/{id}', '41', [block('posts.view', { id: '41' }), block('social.comments', { items: [] })])), '41');
    assert.equal(views.subjectOf(pageOf('/people/{id}', '7', [block('identity.profile', { id: '7' })])), '7');
    assert.equal(views.subjectOf(pageOf('/groups/{id}', '3', [block('groups.view', { id: '3' })])), '3');
    assert.equal(views.subjectOf(pageOf('/people/{id}', '7', [block('identity.profile', { id: '8' })])), null, 'another profile’s header is no page of this one');
    assert.equal(views.subjectOf(pageOf('/', null, [block('timeline.home', { items: [] })])), null, 'the home is kept as it was, not as a view');
    assert.equal(views.subjectOf(pageOf('/posts/{id}', '41', [block('posts.view', null, { error: { status: 404 } })])), null, 'an item the viewer was refused');
    assert.equal(views.subjectOf({ ...pageOf('/x/{id}/{y}', '7', [block('posts.view', {})]), params: { id: '7', y: 'z' } }), null, 'a page of two params');
    const beside = (kind, data, from_path) => block(kind, data, { from_path });
    assert.equal(views.subjectOf(pageOf('/people/{id}', '7', [beside('groups.view', { id: '3' }, false)])), null, 'a group an admin put on a person’s page isn’t what it is about');
    assert.equal(views.subjectOf(pageOf('/people/{id}', '7', [beside('groups.view', { id: '3' }, false), beside('identity.profile', { id: '7' }, true)])), '7');
    assert.equal(views.storedAt('/feed-posts/41'), '41');
    assert.equal(views.storedAt('/people/7'), '7');
    for (const path of ['/', '/people/7/about', '/people/x', '/messages', '/feed-posts/41/']) assert.equal(views.storedAt(path), null, path);
    assert.ok(views.pageIs(pageOf('/people/{id}', '7', []), '/people/7'));
    assert.ok(!views.pageIs(pageOf('/people/{id}', '7', []), '/groups/7'), 'kept for another address');
    assert.ok(!views.pageIs(pageOf('/people/{id}', '7', []), '/people/8'));
});

test('a newer copy of a page is put in place when only its feeds, its item or its comments changed, and drawn anew otherwise', () => {
    const at = (item, comments, side) =>
        pageOf('/posts/{id}', '41', [block('posts.view', item), block('social.comments', comments), block('timeline.profile', { items: [{ id: '1' }] }), block('fields.profile_info', side)]);
    const first = at({ id: '41', counts: 1 }, { items: [] }, { a: 1 });
    assert.equal(views.shape(first), views.shape(at({ id: '41', counts: 2 }, { items: [{ id: 'c' }] }, { a: 1 })), 'its item and comments: in place');
    assert.notEqual(views.shape(first), views.shape(at({ id: '41' }, { items: [] }, { a: 2 })), 'another block’s answer: drawn anew');
    // Every reply changes who replied: drawn anew for it, the page would take a reply being written with it.
    const talk = (people) => pageOf('/discussions/{id}', '41', [block('discussions.view', { id: '41' }), block('discussions.participants', people)]);
    assert.equal(views.shape(talk([])), views.shape(talk([{ replies: 1 }])), 'who replied: in place');
    const failed = at({ id: '41' }, { items: [] }, { a: 1 });
    failed.cells[0].blocks[0] = block('posts.view', null, { error: { status: 404 } });
    assert.notEqual(views.shape(first), views.shape(failed), 'an item that fails now: drawn anew');
    const about = (kind, data, more = []) => ({ layout: 'single', cells: [{ name: 'main', blocks: [{ id: '1', kind, data }, ...more] }] });
    assert.equal(views.shape(about('groups.view', { member_count: 1 })), views.shape(about('groups.view', { member_count: 2 })), 'somebody joined the group: in place');
    assert.equal(views.shape(about('identity.profile', { about: 'a' })), views.shape(about('identity.profile', { about: 'b' })), 'a profile edited: in place');
    assert.notEqual(views.shape(about('identity.profile', { about: 'a' })), views.shape(about('identity.profile', { restricted: true })), 'a profile now restricted: drawn anew');
    assert.notEqual(views.shape(about('groups.view', {})), views.shape(about('groups.view', {}, [{ id: '2', kind: 'timeline.post', data: {} }])), 'a composer more: drawn anew');
});

test('the views a tab keeps are the core’s, and each is a type of the server’s change stream', async () => {
    const { VIEW_TYPES } = await import('../src/sync/protocol.ts');
    const document = JSON.parse(readFileSync(new URL('../../openapi.json', import.meta.url), 'utf8'));
    const declared = Object.keys(document['x-una-sync-types']);
    for (const type of VIEW_TYPES) assert.ok(declared.includes(type), type);
    const core = readFileSync(new URL('../../crates/una-sync-core/src/lib.rs', import.meta.url), 'utf8');
    const views = [...(/pub const VIEWS: &\[\(&str, usize\)\] = &\[(.*?)\];/s.exec(core)?.[1] ?? '').matchAll(/\("(\w+)"/g)].map((m) => m[1]);
    assert.deepEqual([...VIEW_TYPES].sort(), views.sort());
    assert.equal(views.length, 3);
});

test('a kept copy says when its file links stop working', () => {
    const link = (key, at) => `/api/v1/files/${key}?type=image%2Fpng&disposition=inline&expires=${at}&signature=x`;
    assert.equal(views.linksExpire({ cells: [] }), null);
    assert.equal(views.linksExpire({ a: { url: link('k1', 1796160000) }, b: [{ url: link('k2', 1796150000) }] }), 1796150000);
});

console.log(`${passed} sync tests passed`);
