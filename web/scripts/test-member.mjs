// The member app's pure logic (docs/web-member.md): the gate's matcher
// against the cases the server's is held to, where a member elsewhere is
// sent, a feed's list as pages and arrivals change it, and an item as its
// page shows it; a profile's section lists held for one viewer only; and a
// copy that failed told apart from one that was made. Also reads the
// sources for the rules a review would ask about: no markup from the API but
// `*_html` fields, no timers that ask, section lists forgotten with the
// viewer, and no copy that fails in silence.
//
//   node scripts/test-member.mjs

import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { answers, elsewhere } from '../src/app/gate.ts';
import {
    ago,
    append,
    arrive,
    belongs,
    emptyFeed,
    feedSource,
    fileSize,
    firstPage,
    fromActivity,
    fromBlock,
    head,
    itemAt,
    itemPath,
    mediaUrl,
    newer,
    olderPath,
    ownScreen,
    placeOwn,
    reveal,
    safeUrl,
    share,
    streamList,
    without,
} from '../src/member/model.ts';
import { wrote } from '../src/app/clipboard.ts';
import { closed, heldPages } from '../src/profiles/held.ts';
import { screenAt as groupScreenAt } from '../src/groups/routes.ts';
import { messagesAt } from '../src/messages/routes.ts';
import { threadsAt } from '../src/threads/routes.ts';
import { searchAt } from '../src/search/routes.ts';
import { paymentsAt } from '../src/payments/routes.ts';
import { NEW_PROFILE, SECTIONS, settingsAt } from '../src/settings/routes.ts';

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

// ---------- The addresses the app draws itself ----------
// una-rs answers 404 for an address the layout has no page for, unless the gate's default list has it
// (crates/una-web/src/gate.rs, `may_draw`): a screen of the app's own that the list lacks would be a 404.
test('every address the app draws without the layout is in the list una-rs answers by', () => {
    const src = (path) => readFileSync(new URL(path, import.meta.url), 'utf8');
    const rs = src('../../crates/una-web/src/lib.rs');
    const routes = [...rs.slice(rs.indexOf('pub const MEMBER_ROUTES')).split('];')[0].matchAll(/"([^"]+)"/g)].map((m) => m[1]);
    // By the function that knows a screen's address, the module it is of and an address of each of its screens.
    const screens = {
        screenAt: [groupScreenAt, ['/groups/7/join']],
        messagesAt: [messagesAt, ['/messages', '/messages/new', '/messages/saved', '/messages/search', '/messages/7', '/messages/7/details']],
        threadsAt: [threadsAt, ['/groups/7/threads', '/groups/7/threads/8', '/groups/7/threads/8/9', '/threads', '/threads/new', '/threads/7']],
        searchAt: [searchAt, ['/search']],
        paymentsAt: [paymentsAt, ['/payments/roles', '/payments/orders/7']],
        settingsAt: [settingsAt, ['/confirm', '/settings', NEW_PROFILE, ...SECTIONS.map((s) => s.path)]],
    };
    const page = src('../src/member/page.tsx');
    // What MemberPage asks before it asks the layout, one memo each, where the gate answers the page (`here`).
    const own = page.slice(page.indexOf('export function MemberPage'));
    const asked = [...own.slice(0, own.indexOf('return (')).matchAll(/createMemo\(\(\) => \(?here\(\) (?:\?|&&) (\w+At)\(/g)].map((m) => m[1]);
    assert.deepEqual(asked.sort(), Object.keys(screens).sort(), "MemberPage's screens, each with its addresses here and in MEMBER_ROUTES");
    for (const [name, [at, paths]] of Object.entries(screens)) {
        for (const path of paths) {
            assert.ok(at(path), `${name} knows ${path}`);
            // Itself, not by a pattern's place: `may_draw` takes only a number there, so `/messages/{id}` isn't `/messages/new`.
            assert.ok(routes.includes(path.replace('7', '{id}').replace('8', '{channel}').replace('9', '{message}')), `${path} is in MEMBER_ROUTES`);
        }
        // `{id}` is a number in every one of them, which `may_draw` counts on.
        for (const path of paths) for (const n of ['7', '8', '9']) if (path.includes(n)) assert.equal(at(path.replace(n, 'x')), null, `${name}: ${path} without a number`);
    }
});

// A move to one is no page the member app draws, so it has nothing to wait for (member/page.tsx, `ours`).
test('every screen main.tsx routes by itself is known as one, and no other address', () => {
    const main = readFileSync(new URL('../src/main.tsx', import.meta.url), 'utf8');
    const own = [...main.matchAll(/\{ path: '([^']+)', component/g)].map((m) => m[1]).filter((p) => p !== '*path');
    assert.ok(own.length > 10, own.join());
    for (const path of own.map((p) => p.replace(/\*\w+$/, 'x/y'))) assert.ok(ownScreen(path), path);
    for (const path of ['/about', '/terms', '/studios', '/uix', '/sign-in/x', '/auth/callback', '/people/7', '/messages']) assert.ok(!ownScreen(path), path);
});

// ---------- A profile's section lists (src/profiles/held.ts) ----------
test('a section list is held until the viewer changes, the latest few of them', () => {
    const held = heldPages(2);
    for (const key of ['a', 'b', 'a', 'c']) held.keep(key, `page ${key}`, held.era());
    assert.equal(held.get('a'), 'page a');
    assert.equal(held.get('b'), undefined, 'the one held longest ago goes first');
    held.forget();
    assert.equal(held.get('a'), undefined);
    assert.equal(held.get('c'), undefined);
});
test('an answer asked for by the last viewer is not held for the next', () => {
    const held = heldPages(2);
    const asked = held.era();
    held.forget();
    held.keep('a', 'page', asked);
    assert.equal(held.get('a'), undefined);
    held.keep('a', 'theirs', held.era());
    assert.equal(held.get('a'), 'theirs');
});
test('a refusal closes the list, and what passes does not', () => {
    for (const status of [401, 403, 404]) assert.ok(closed(status), `${status}`);
    for (const status of [0, 409, 429, 500, 503]) assert.ok(!closed(status), `${status}`);
});
test('the member store forgets the section lists with the rest', () => {
    const src = readFileSync(new URL('../src/profiles/sections.tsx', import.meta.url), 'utf8');
    assert.match(src, /^const held = heldPages/m);
    assert.match(src, /^dropped\.add\(held\.forget\);$/m);
    assert.doesNotMatch(src, /^(const|let) \w+ = new (Map|Set)\b/m, 'nothing else kept outside the component');
});

// ---------- Copying (src/app/clipboard.ts) ----------
await (async () => {
    const texts = [];
    const outcomes = [
        await wrote({ writeText: async (text) => void texts.push(text) }, 'a link'),
        await wrote({ writeText: () => Promise.reject(new Error('NotAllowedError')) }, 'x'),
        await wrote({ writeText: () => { throw new Error('at once'); } }, 'x'),
        await wrote(undefined, 'x'),
    ];
    test('a copy refused, or with no clipboard, is not told as copied', () => {
        assert.deepEqual(texts, ['a link']);
        assert.deepEqual(outcomes, [true, false, false, false]);
    });
})();
test('every copy says how it went: the clipboard is written through app/clipboard.ts', () => {
    const src = new URL('../src/', import.meta.url);
    const writes = readdirSync(src, { recursive: true }).filter((f) => /\.tsx?$/.test(f) && !f.startsWith('showcase/') && /\.writeText\(/.test(readFileSync(new URL(f, src), 'utf8')));
    assert.deepEqual(writes, ['app/clipboard.ts']);
});

// ---------- The gate ----------
const cases = JSON.parse(readFileSync(fileURLToPath(new URL('./fixtures/member-routes.json', import.meta.url)), 'utf8'));
test('the app matches paths as the server does', () => {
    assert.ok(cases.length > 20);
    for (const c of cases) assert.equal(answers(c.routes, c.path), c.answers, `${JSON.stringify(c.routes)} ${c.path}`);
});
test('a member elsewhere keeps the path, the query and the fragment', () => {
    const at = (pathname, search = '', hash = '') => ({ pathname, search, hash });
    assert.equal(elsewhere('https://neo.example', at('/people', '?q=a%20b', '#top')), 'https://neo.example/people?q=a%20b#top');
    assert.equal(elsewhere('https://neo.example/', at('/people')), 'https://neo.example/people');
    assert.equal(elsewhere('https://example.org/neo', at('/people')), 'https://example.org/neo/people');
    assert.equal(elsewhere('http://localhost:3000', at('/')), 'http://localhost:3000/');
});
test('no other client, or an address that isn’t one: nowhere', () => {
    const at = { pathname: '/people', search: '', hash: '' };
    for (const bad of ['', 'neo.example', '//neo.example', 'javascript:alert(1)', 'data:text/html,x', 'https://user@neo.example', 'https://neo.example/?x=1', 'https://neo.example/#x', 'https://neo.example\\@evil.example', ' https://neo.example'])
        assert.equal(elsewhere(bad, at), null, bad);
    assert.equal(elsewhere('https://neo.example', { pathname: 'evil.example', search: '', hash: '' }), null);
});
test('nothing in a path names another host', () => {
    for (const pathname of ['//evil.example/x', '/\\evil.example', '/@evil.example', '/https://evil.example', '/%2F%2Fevil.example']) {
        const to = elsewhere('https://neo.example', { pathname, search: '', hash: '' });
        assert.equal(new URL(to).host, 'neo.example', `${pathname} → ${to}`);
    }
});

// ---------- A feed's list ----------
const page = (ids, next = null) => ({ items: ids.map((id) => ({ id })), next_cursor: next });
test('ids compare as numbers, whatever their length', () => {
    assert.ok(newer('10', '9'));
    assert.ok(newer('1779900822365143040', '1779900822287548416'));
    assert.ok(!newer('5', '5'));
    assert.ok(!newer('999', '1000'));
});
test('a first page, then older ones, never an activity twice', () => {
    let s = firstPage(page(['9', '8', '8', '7'], 'c1'));
    assert.deepEqual(s, { ids: ['9', '8', '7'], next: 'c1', fresh: [], gap: false });
    s = append(s, page(['7', '6', '5'], 'c2'));
    assert.deepEqual(s.ids, ['9', '8', '7', '6', '5']);
    assert.equal(s.next, 'c2');
    s = append(s, page([], null));
    assert.equal(s.next, null);
    assert.deepEqual(emptyFeed(), { ids: [], next: null, fresh: [], gap: false });
});
test('what arrives waits, newest first, and what is shown doesn’t move', () => {
    const start = firstPage(page(['9', '8'], 'c'));
    let s = arrive(start, ['11']);
    s = arrive(s, ['12', '11', '9']);
    assert.deepEqual(s.ids, ['9', '8']);
    assert.deepEqual(s.fresh, ['12', '11']);
    // Nothing new: the same state, so nothing redraws.
    assert.equal(arrive(s, ['12']), s);
    assert.equal(arrive(s, []), s);
    // An older page that holds one of them doesn't show it under the others.
    assert.deepEqual(append(s, page(['11', '7'], null)).ids, ['9', '8', '7']);
    const gap = arrive(s, [], true);
    assert.equal(gap.gap, true);
    assert.equal(arrive(gap, [], true), gap);
});
test('shown, they go above the feed but under what its top keeps in place', () => {
    const s = arrive(firstPage(page(['3', '9', '8'], null)), ['12', '11']);
    assert.deepEqual(reveal(s).ids, ['12', '11', '3', '9', '8']);
    const pinned = reveal(s, (id) => id === '3');
    assert.deepEqual(pinned.ids, ['3', '12', '11', '9', '8']);
    assert.deepEqual(pinned.fresh, []);
    assert.equal(reveal(pinned), pinned);
});
test("the member's own post the outbox sent goes on top alone: what waits behind N new posts stays there", () => {
    const s = arrive(firstPage(page(['3', '9', '8'], null)), ['12', '11']);
    const placed = placeOwn(s, '13', (id) => id === '3');
    assert.deepEqual(placed.ids, ['3', '13', '9', '8']);
    assert.deepEqual(placed.fresh, ['12', '11']);
    // Waiting already (the stream brought it first): moved up, not shown twice.
    const came = placeOwn(s, '12');
    assert.deepEqual([came.ids, came.fresh], [['12', '3', '9', '8'], ['11']]);
    assert.equal(placeOwn(came, '12'), came);
});
test('a tombstone takes an activity out, shown or waiting', () => {
    const s = arrive(firstPage(page(['9', '8'], null)), ['11']);
    assert.deepEqual(without(s, '9').ids, ['8']);
    assert.deepEqual(without(s, '11').fresh, []);
    assert.equal(without(s, '404'), s);
});
test('the head is the newest a feed has, waiting ones too', () => {
    assert.equal(head(emptyFeed()), '1');
    assert.equal(head(firstPage(page(['3', '90', '100'], null))), '100');
    assert.equal(head(arrive(firstPage(page(['9'], null)), ['12'])), '12');
});
test('which feed the stream feeds, and which take what reaches the home', () => {
    const home = feedSource('timeline.for_you', '/api/v1/feeds/for-you?limit=20');
    const mine = feedSource('timeline.profile', '/api/v1/profiles/42/timeline');
    const theirs = feedSource('timeline.profile', '/api/v1/profiles/43/timeline?limit=5');
    const pub = feedSource('timeline.public', '/api/v1/feeds/public?limit=20');
    const hot = feedSource('timeline.hot', '/api/v1/feeds/hot?limit=5');
    assert.equal(streamList(home), 'home');
    assert.equal(streamList(feedSource('timeline.home', '/api/v1/feeds/home')), 'home');
    for (const s of [mine, pub, hot]) assert.equal(streamList(s), null);
    assert.equal(mine.owner, '42');
    assert.equal(theirs.owner, '43');
    assert.equal(feedSource('timeline.profile', 'https://evil.example/api/v1/profiles/42/timeline').owner, null);
    const a = (over = {}) => ({ verb: 'posted', owner_id: '42', actor: { id: '42' }, object: { audience: 'public', anonymous: false }, ...over });
    assert.ok(belongs(home, a()));
    assert.ok(belongs(mine, a()));
    assert.ok(!belongs(theirs, a()));
    // Posted by them in a group: on their timeline; anonymously: not.
    assert.ok(belongs(mine, a({ owner_id: '7' })));
    assert.ok(!belongs(mine, a({ owner_id: '7', object: { audience: 'public', anonymous: true } })));
    assert.ok(belongs(feedSource('timeline.profile', '/api/v1/profiles/7/timeline'), a({ owner_id: '7' })));
    assert.ok(belongs(pub, a()));
    assert.ok(!belongs(pub, a({ verb: 'reposted' })));
    assert.ok(!belongs(pub, a({ object: { audience: 'friends', anonymous: false } })));
    assert.ok(!belongs(hot, a()));
    assert.ok(!belongs(feedSource('timeline.profile', null), a()));
});
test('an older page is the block’s endpoint with the cursor, and only the API’s', () => {
    assert.equal(olderPath('/api/v1/feeds/public?limit=20', 'a b&c'), '/feeds/public?limit=20&cursor=a%20b%26c');
    assert.equal(olderPath('/api/v1/profiles/42/timeline', 'x'), '/profiles/42/timeline?cursor=x');
    assert.equal(olderPath('/api/v1/feeds/public?cursor=old&limit=20', 'new'), '/feeds/public?limit=20&cursor=new');
    assert.equal(olderPath('/api/v1/feeds/public?limit=20&cursor=old', 'new'), '/feeds/public?limit=20&cursor=new');
    assert.equal(olderPath('https://evil.example/api/v1/feeds/public', 'x'), null);
    assert.equal(olderPath('//evil.example/x', 'x'), null);
    assert.equal(olderPath('timeline.public', 'x'), null);
});

// ---------- Items ----------
test('an item’s page by its kind, and back', () => {
    assert.equal(itemPath('feed_post', '12'), '/feed-posts/12');
    assert.equal(itemPath('event', '12'), '/events/12');
    assert.equal(itemPath('course', '12'), null);
    assert.deepEqual(itemAt('/feed-posts/12'), { kind: 'feed_post', id: '12' });
    assert.deepEqual(itemAt('/albums/12/'), { kind: 'album', id: '12' });
    for (const path of ['/', '/posts', '/posts/x', '/posts/12/edit', '/people/12', '/updates']) assert.equal(itemAt(path), null, path);
});
const activity = {
    id: '100',
    verb: 'posted',
    actor: { id: '42', display_name: 'A' },
    owner_id: '42',
    created_at: '2026-11-20T10:00:00Z',
    version: 'v1',
    object: {
        id: '99',
        kind: 'feed_post',
        author: { id: '42', display_name: 'A' },
        anonymous: false,
        audience: 'friends',
        card: { title: null, text: 'Hello', body_html: '<p>Hello</p>' },
        media: [{ id: 'm1', kind: 'image' }],
        poll: null,
        links: [],
        stats: { comments: 2, reactions: 3, reposts: 1, views: 10 },
        published_at: '2026-11-20T10:00:01Z',
        viewer: { reaction: null, favorited: false, can_react: true, can_comment: true, can_edit: false, can_delete: true },
    },
};
test('what a feed holds of an item', () => {
    const s = fromActivity(activity);
    assert.equal(s.id, '99');
    assert.equal(s.kind, 'feed_post');
    assert.equal(s.title, '');
    assert.equal(s.body_html, '<p>Hello</p>');
    assert.equal(s.audience, 'friends');
    assert.equal(s.at, '2026-11-20T10:00:01Z');
    assert.deepEqual(s.counts, { reactions: 3, comments: 2, reposts: 1, views: 10, score: null });
    assert.deepEqual(s.mine, { reaction: null, vote: null, favorited: false });
    assert.deepEqual(s.may, { edit: false, remove: true, comment: true, react: true });
    assert.equal(s.whole, false);
    // A guest's copy has no viewer: nothing is offered.
    assert.equal(fromActivity({ ...activity, object: { ...activity.object, viewer: null } }).may, null);
});
test('an item’s page, from each block that is one', () => {
    assert.equal(fromBlock('timeline.feed_post', activity).whole, true);
    const post = fromBlock('posts.view', { id: '5', title: 'T', summary: 'S', body_html: '<p>B</p>', author: null, anonymous: true, audience: 'public', cover: { id: 'c' }, media: [{ id: 'c' }, { id: 'm' }], stats: { comments: 1, reactions: 0, views: 4 }, viewer: { can_edit: true, can_delete: true }, published_at: null, created_at: '2026-01-01T00:00:00Z' });
    assert.equal(post.kind, 'post');
    assert.equal(post.anonymous, true);
    assert.equal(post.text, '');
    assert.deepEqual(post.media.map((m) => m.id), ['c', 'm']);
    assert.equal(post.counts.reposts, null);
    assert.equal(post.at, '2026-01-01T00:00:00Z');
    assert.deepEqual(post.may, { edit: true, remove: true, comment: false, react: false });
    const photo = fromBlock('photos.view', { id: '6', kind: 'photo', title: 'P', text_html: '', excerpt: 'E', media: { id: 'm' }, audience: 'members', stats: {} });
    assert.equal(photo.kind, 'photo');
    assert.equal(photo.body_html, null);
    assert.equal(photo.text, 'E');
    assert.equal(photo.media.length, 1);
    const event = fromBlock('events.view', { id: '7', title: 'E', starts_at: '2027-01-01T10:00:00Z', timezone: 'Europe/Riga', going_count: 3, cover: { id: 'c' }, stats: {} });
    assert.equal(event.kind, 'event');
    assert.deepEqual(event.event, { starts_at: '2027-01-01T10:00:00Z', ends_at: null, all_day: false, timezone: 'Europe/Riga', location: null, online_url: null, capacity: null, going: 3, answered: false, cover: { id: 'c' } });
    // Its chat is for those who answered going or maybe, and for who made it, whom the page knows; not for who may edit it.
    for (const [viewer, answered] of [[{ can_edit: true }, false], [{ rsvp: 'going' }, true], [{ rsvp: 'maybe' }, true], [{ rsvp: null }, false], [null, false]])
        assert.equal(fromBlock('events.view', { id: '7', title: 'E', starts_at: '2027-01-01T10:00:00Z', viewer }).event.answered, answered, JSON.stringify(viewer));
    const talk = fromBlock('discussions.view', { id: '8', title: 'D', locked: true, resolved: true, pinned: false, stats: { replies: 4 } });
    assert.deepEqual(talk.marks, ['locked', 'resolved']);
    assert.equal(talk.counts.comments, 4);
    assert.equal(fromBlock('albums.view', { id: '9', title: 'A' }).kind, 'album');
    // What only those who may edit it are answered at all: a draft, one waiting for its day, one hidden.
    for (const state of ['draft', 'scheduled', 'hidden']) assert.deepEqual(fromBlock('posts.view', { id: '5', title: 'T', state }).marks, [state]);
    for (const state of ['published', 'processing', undefined]) assert.deepEqual(fromBlock('events.view', { id: '5', title: 'T', state }).marks, []);
    // How to join an event from anywhere, and how many can.
    const online = fromBlock('events.view', { id: '7', title: 'E', starts_at: '2027-01-01T10:00:00Z', online_url: 'https://meet.example/room', capacity: 25 });
    assert.equal(online.event.online_url, 'https://meet.example/room');
    assert.equal(online.event.capacity, 25);
    // A video on another site: its address, unless a preview of it is drawn, or it isn't one to follow.
    const video = (more) => fromBlock('videos.view', { id: '6', kind: 'video', title: 'V', media: null, embed_url: 'https://video.example.test/watch?v=1', links: [], ...more }).embed;
    const preview = { url: 'https://video.example.test/watch?v=1', host: 'video.example.test', title: 'A film', description: '' };
    assert.equal(video({}), 'https://video.example.test/watch?v=1');
    assert.equal(video({ links: [{ ...preview, title: '', state: 'failed' }] }), 'https://video.example.test/watch?v=1');
    assert.equal(video({ links: [preview] }), null);
    assert.equal(video({ media: { id: 'm' } }), null);
    assert.equal(video({ embed_url: null }), null);
    assert.equal(video({ embed_url: 'javascript:alert(1)' }), null);
    // Not an item's block, and an answer that isn't one.
    assert.equal(fromBlock('social.comments', { items: [] }), null);
    assert.equal(fromBlock('posts.view', null), null);
    assert.equal(fromBlock('posts.view', { title: 'no id' }), null);
    assert.equal(fromBlock('timeline.feed_post', { id: '1' }), null);
});
test('only http and https addresses are followed', () => {
    assert.equal(safeUrl('https://example.com/a?b=1'), 'https://example.com/a?b=1');
    assert.equal(safeUrl('HTTP://example.com'), 'HTTP://example.com');
    for (const bad of ['javascript:alert(1)', ' javascript:alert(1)', 'data:text/html,x', '//example.com', '/local', 'https://a b', '', null, undefined, 'vbscript:x', 'java\nscript:x']) assert.equal(safeUrl(bad), null, String(bad));
});
test('a media row’s address by size, with its fallbacks', () => {
    const image = { kind: 'image', url: 'o', variants: { thumb: { url: 't' }, large: { url: 'l' } } };
    assert.equal(mediaUrl(image, 'medium'), 'l');
    assert.equal(mediaUrl(image, 'thumb'), 't');
    assert.equal(mediaUrl({ kind: 'image', url: 'o', variants: {} }, 'large'), 'o');
    assert.equal(mediaUrl({ kind: 'file', url: 'o', variants: {} }, 'large'), '');
    assert.equal(mediaUrl({ kind: 'video', url: 'o', variants: { poster: { url: 'p' } } }, 'mp4'), 'o');
    assert.equal(mediaUrl({ kind: 'video', url: 'o', variants: { poster: { url: 'p' } } }, 'poster'), 'p');
    assert.equal(mediaUrl(null, 'large'), '');
});
test('sizes, shares and how long ago', () => {
    assert.deepEqual(fileSize(900), [900, 'b']);
    assert.deepEqual(fileSize(1536), [1.5, 'kb']);
    assert.deepEqual(fileSize(5 * 1024 ** 2), [5, 'mb']);
    assert.deepEqual(fileSize(3 * 1024 ** 3), [3, 'gb']);
    assert.equal(share(1, 3), 33);
    assert.equal(share(null, 3), 0);
    assert.equal(share(2, 0), 0);
    const now = Date.parse('2026-11-23T12:00:00Z');
    assert.deepEqual(ago('2026-11-23T11:59:30Z', now), [0, 'second']);
    assert.deepEqual(ago('2026-11-23T11:30:00Z', now), [-30, 'minute']);
    assert.deepEqual(ago('2026-11-23T07:00:00Z', now), [-5, 'hour']);
    assert.deepEqual(ago('2026-11-20T12:00:00Z', now), [-3, 'day']);
    assert.equal(ago('2026-11-10T12:00:00Z', now), null);
    assert.equal(ago('2026-11-24T12:00:00Z', now), null);
    assert.equal(ago('not a date', now), null);
});

// ---------- The sources ----------
const dir = fileURLToPath(new URL('../src/member/', import.meta.url));
const sources = readdirSync(dir)
    .filter((f) => /\.tsx?$/.test(f))
    .map((f) => [f, readFileSync(dir + f, 'utf8')]);
test('the only markup taken from the API is a field named *_html', () => {
    let found = 0;
    for (const [file, text] of sources) {
        for (const m of text.matchAll(/innerHTML=\{([^}]*)\}/g)) {
            found++;
            assert.match(m[1], /^props\.shown\.body_html \?\? ''$/, `${file}: innerHTML={${m[1]}}`);
        }
        assert.ok(!/\.innerHTML\s*=|insertAdjacentHTML|outerHTML|document\.write|\beval\(|new Function/.test(text), `${file} writes markup`);
    }
    assert.equal(found, 1);
});
test('nothing in the member app asks on a timer', () => {
    for (const [file, text] of sources) assert.ok(!/setInterval/.test(text), `${file} has an interval`);
});
test('a link out of the app tells the other site nothing', () => {
    for (const [file, text] of sources) for (const m of text.matchAll(/<a[^>]*target="_blank"[^>]*>/g)) assert.match(m[0], /rel="noopener noreferrer nofollow"/, `${file}: ${m[0]}`);
});

if (process.exitCode) console.error('test-member: failed');
else console.log(`test-member: ${passed} tests passed`);
