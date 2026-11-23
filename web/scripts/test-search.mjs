// The search page (docs/web-member-search.md): which address is which and
// back; the tabs a site's modules give; what each list asks una-rs; a found
// item as its row and the words marked in it; the recent searches a browser
// keeps. Also holds the client to the server (each kind's name and module
// as the modules declare them, the gate's default list, the catalog in
// English and Russian) and reads the sources for the review's rules: no
// markup, nothing asked on a timer, nothing written, and the guests' and
// the members' pages carrying only the addresses and a lazy import.
//
//   node scripts/test-search.mjs

import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { answers } from '../src/app/gate.ts';
import {
    addPage,
    CONTENT,
    clip,
    contentPath,
    groupsPath,
    hitPath,
    hitRow,
    isContent,
    marked,
    peoplePath,
    recalled,
    recentKey,
    RECENT,
    tabsFor,
    withoutSearch,
    withSearch,
    wordsOf,
} from '../src/search/model.ts';
import { clean, MAX_LENGTH, searchable, searchAt, searchPath, TABS } from '../src/search/routes.ts';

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
const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8');

// ---------- Addresses ----------
test('/search is the page, with the words in q and a kind in kind; nothing else is', () => {
    assert.deepEqual(searchAt('/search', '?q=kayak'), { q: 'kayak', tab: 'all' });
    assert.deepEqual(searchAt('/search/', '?q=kayak&kind=posts'), { q: 'kayak', tab: 'posts' });
    assert.deepEqual(searchAt('/search', '?kind=feed-posts&q=%20sea%20'), { q: 'sea', tab: 'feed-posts' });
    assert.deepEqual(searchAt('/search', ''), { q: '', tab: 'all' });
    assert.deepEqual(searchAt('/search', '?q=x&kind=nonsense'), { q: 'x', tab: 'all' }, 'an unknown kind is everything');
    assert.deepEqual(searchAt('/search', '?q=x&kind=all'), { q: 'x', tab: 'all' });
    for (const path of ['/search/people', '/searches', '/messages/search', '/', '/people']) assert.equal(searchAt(path, '?q=x'), null, path);
});
test('an address is made back from what it shows, with no empty parts', () => {
    assert.equal(searchPath(''), '/search');
    assert.equal(searchPath('  '), '/search');
    assert.equal(searchPath('kayak'), '/search?q=kayak');
    assert.equal(searchPath('sea kayak', 'people'), '/search?q=sea+kayak&kind=people');
    assert.equal(searchPath('a&b=c#d', 'feed-posts'), '/search?q=a%26b%3Dc%23d&kind=feed-posts');
    for (const tab of TABS) {
        const url = new URL('http://x' + searchPath('“quoted” -not, тест 🚀', tab));
        assert.deepEqual(searchAt(url.pathname, url.search), { q: '“quoted” -not, тест 🚀', tab }, tab);
    }
});
test('words are trimmed and cut at 200 characters as una-rs counts them; two make a search', () => {
    assert.equal(clean('  hi  '), 'hi');
    assert.equal([...clean('🚀'.repeat(250))].length, MAX_LENGTH);
    assert.equal([...searchAt('/search', `?q=${'я'.repeat(300)}`).q].length, MAX_LENGTH);
    assert.ok(!searchable('a'));
    assert.ok(!searchable(' a '));
    assert.ok(searchable('ab'));
    assert.ok(searchable('🚀🚀'), 'two emoji are two characters');
    assert.ok(!searchable('🚀'), 'one emoji is one, not two UTF-16 units');
});

// ---------- Tabs and lists ----------
test('the tabs are the kinds the site has: people always, groups and content by their modules', () => {
    assert.deepEqual(tabsFor(TABS, null), [...TABS], 'not known: every tab');
    assert.deepEqual(tabsFor(TABS, []), ['all', 'people']);
    assert.deepEqual(tabsFor(TABS, ['groups', 'timeline', 'photos']), ['all', 'people', 'groups', 'feed-posts', 'photos']);
    assert.deepEqual(tabsFor(TABS, ['posts', 'discussions', 'events', 'videos', 'files', 'albums', 'messages']), ['all', 'people', 'posts', 'discussions', 'events', 'videos', 'files', 'albums']);
    for (const tab of TABS) assert.equal(isContent(tab), !['all', 'people', 'groups'].includes(tab), tab);
});
test('each list asks its route a page at a time, the words bound, the cursor passed on', () => {
    assert.equal(peoplePath('ana b', null), '/search/people?q=ana+b&limit=20');
    assert.equal(peoplePath('ana', 'c1', 3), '/search/people?q=ana&limit=3&cursor=c1');
    assert.equal(groupsPath('kites', null, 3), '/groups?q=kites&limit=3');
    assert.equal(contentPath('sea', null, null), '/search/content?q=sea&limit=20');
    assert.equal(contentPath('sea', 'feed-posts', 'c2'), '/search/content?q=sea&kind=feed_post&limit=20&cursor=c2');
    assert.equal(contentPath('a&kind=x', 'posts', null), '/search/content?q=a%26kind%3Dx&kind=post&limit=20');
});
test('a page more adds what is new and keeps the next cursor', () => {
    const one = addPage(null, { items: [{ id: '1' }, { id: '2' }], next_cursor: 'c' });
    assert.deepEqual(one, { items: [{ id: '1' }, { id: '2' }], next: 'c' });
    assert.deepEqual(addPage(one, { items: [{ id: '2' }, { id: '3' }], next_cursor: null }), { items: [{ id: '1' }, { id: '2' }, { id: '3' }], next: null });
});

// ---------- A found item ----------
const hit = (more = {}) => ({ id: '12', kind: 'post', author: { id: '7', display_name: 'Ana', kind: 'person' }, card: { title: 'Kayaks', text: 'All about kayaks.', body_html: null }, published_at: '2026-11-20T10:00:00Z', ...more });
test('a found item leads to its page by its kind; one with no page here leads nowhere', () => {
    assert.equal(hitPath('post', '12'), '/posts/12');
    assert.equal(hitPath('feed_post', '12'), '/feed-posts/12');
    assert.equal(hitPath('photo', '9'), '/photos/9');
    assert.equal(hitPath('note', '9'), null);
    assert.equal(hitPath('__proto__', '9'), null);
    // The member's item pages are at the same addresses (member/model.ts).
    const bases = read('../src/member/model.ts').match(/const BASES[^}]+\}/)[0];
    for (const [tab, c] of Object.entries(CONTENT)) assert.ok(bases.includes(`${c.kind}: '${tab}'`) || bases.includes(`${c.kind}: "${tab}"`), `${c.kind} → ${tab}`);
});
test('its row: the title when it has one, the start of its words, who and when', () => {
    assert.deepEqual(hitRow(hit()), { id: '12', kind: 'post', title: 'Kayaks', text: 'All about kayaks.', href: '/posts/12', author: hit().author, at: '2026-11-20T10:00:00Z' });
    const untitled = hitRow(hit({ kind: 'feed_post', card: { title: null, text: '  Out on   the water\n\ttoday ', body_html: null }, author: null }));
    assert.equal(untitled.title, '');
    assert.equal(untitled.text, 'Out on the water today');
    assert.equal(untitled.author, null);
    const long = hitRow(hit({ card: { title: '  ', text: 'word '.repeat(100), body_html: null } }));
    assert.ok([...long.text].length <= 280 && long.text.endsWith('…'), long.text);
});
test('clip cuts at a word, with an ellipsis, counting characters', () => {
    assert.equal(clip('short', 10), 'short');
    assert.equal(clip('one two three four', 12), 'one two…');
    assert.equal([...clip('🚀'.repeat(20), 10)].length, 10);
});
test('the words to mark: the search syntax left out, each once, longest first', () => {
    assert.deepEqual(wordsOf('Sea kayak'), ['kayak', 'sea']);
    assert.deepEqual(wordsOf('"sea kayak" or canoe -raft a'), ['kayak', 'canoe', 'sea']);
    assert.deepEqual(wordsOf('Kayak kayak KAYAK'), ['kayak']);
    assert.deepEqual(wordsOf('«Байдарка» и море'), ['байдарка', 'море']);
    assert.deepEqual(wordsOf('- or'), []);
});
test('marking finds the words whatever their case, and treats them as text', () => {
    assert.deepEqual(marked('A Kayak and a kayaker', ['kayak']), [
        { text: 'A ', mark: false },
        { text: 'Kayak', mark: true },
        { text: ' and a ', mark: false },
        { text: 'kayak', mark: true },
        { text: 'er', mark: false },
    ]);
    assert.deepEqual(marked('Байдарка на МОРЕ', ['море']), [{ text: 'Байдарка на ', mark: false }, { text: 'МОРЕ', mark: true }]);
    assert.deepEqual(marked('a.b (c) [d]*', ['(c)', 'b']), [{ text: 'a.', mark: false }, { text: 'b', mark: true }, { text: ' ', mark: false }, { text: '(c)', mark: true }, { text: ' [d]*', mark: false }]);
    assert.deepEqual(marked('plain', []), [{ text: 'plain', mark: false }]);
    assert.deepEqual(marked('', ['x']), []);
});

// ---------- Recent searches ----------
test('recent searches: newest first, once whatever the case, eight at most, per account', () => {
    let list = [];
    for (const q of ['one', 'two', 'three']) list = withSearch(list, q);
    assert.deepEqual(list, ['three', 'two', 'one']);
    assert.deepEqual(withSearch(list, 'ONE'), ['ONE', 'three', 'two']);
    for (let i = 0; i < 20; i++) list = withSearch(list, `q${i}`);
    assert.equal(list.length, RECENT);
    assert.equal(list[0], 'q19');
    assert.deepEqual(withoutSearch(['a', 'b'], 'a'), ['b']);
    assert.equal(recentKey('42'), 'una.search.recent.42');
    assert.equal(recentKey(null), 'una.search.recent');
    assert.notEqual(recentKey('42'), recentKey('43'));
});
test('what a browser kept is read as words or not at all', () => {
    assert.deepEqual(recalled(null), []);
    assert.deepEqual(recalled('not json'), []);
    assert.deepEqual(recalled('{"a":1}'), []);
    assert.deepEqual(recalled('["a", 1, null, "", "  ", "b"]'), ['a', 'b']);
    assert.deepEqual(recalled(JSON.stringify(['x'.repeat(201), 'ok'])), ['ok']);
    assert.equal(recalled(JSON.stringify(Array.from({ length: 30 }, (_, i) => `q${i}`))).length, RECENT);
});

// ---------- The server's side ----------
test('each kind is the search kind and module its module declares', () => {
    for (const [tab, c] of Object.entries(CONTENT)) {
        const module = { 'feed-posts': 'timeline', posts: 'posts', discussions: 'discussions', events: 'events', photos: 'files', videos: 'files', files: 'files', albums: 'albums' }[tab];
        const src = read(`../../modules/${module}/src/lib.rs`);
        assert.ok(src.includes(`name: "${c.module}"`), `${tab}: module ${c.module} in modules/${module}`);
        assert.ok(src.includes(`"${c.kind}"`), `${tab}: kind ${c.kind} in modules/${module}`);
    }
});
test('the gate’s default list answers /search, and una.example.toml lists it', () => {
    const toml = read('../../una.example.toml');
    const lib = read('../../crates/una-web/src/lib.rs');
    const routes = [...lib.slice(lib.indexOf('pub const MEMBER_ROUTES')).split('];')[0].matchAll(/"([^"]+)"/g)].map((m) => m[1]);
    assert.ok(answers(routes, '/search'));
    assert.ok(answers(routes, '/search/'));
    assert.ok(!answers(routes, '/search/people'));
    assert.ok(/member_routes = \[[^\]]*"\/search"/.test(toml));
});
test('every word the page and the palette say is in the catalog, in English and in Russian', () => {
    const en = JSON.parse(read('../../crates/una-web/i18n/en.json'));
    const ru = JSON.parse(read('../../crates/una-web/i18n/ru.json'));
    const sources = ['../src/search/screen.tsx', '../src/frame/palette.tsx'].map(read).join('\n');
    const keys = new Set([...sources.matchAll(/t\('(web\.(?:search|palette)\.[a-z_.]+)'/g)].map((m) => m[1]));
    for (const tab of TABS) keys.add(`web.search.tab.${tab.replace('-', '_')}`);
    assert.ok(keys.size > 30, `${keys.size} keys`);
    for (const k of keys) {
        assert.ok(typeof en[k] === 'string', `en lacks ${k}`);
        assert.ok(typeof ru[k] === 'string' && ru[k] !== en[k], `ru lacks ${k}`);
        assert.deepEqual([...ru[k].matchAll(/\{(\w+)/g)].map((m) => m[1]).sort(), [...en[k].matchAll(/\{(\w+)/g)].map((m) => m[1]).sort(), k);
    }
});

// ---------- The sources ----------
const dir = fileURLToPath(new URL('../src/search/', import.meta.url));
const sources = readdirSync(dir)
    .filter((f) => /\.tsx?$/.test(f))
    .map((f) => [f, readFileSync(dir + f, 'utf8')]);
test('no markup from anywhere: a found item’s words are text, its marks elements', () => {
    for (const [f, src] of sources) assert.ok(!/innerHTML|outerHTML|insertAdjacentHTML/.test(src), f);
});
test('nothing on a timer, nothing written but by a row’s actions', () => {
    for (const [f, src] of sources) {
        assert.ok(!/setInterval|setTimeout/.test(src), f);
        assert.ok(!/\bfetch\(|from '\.\.\/app\/send'/.test(src), f);
    }
});
test('routes.ts imports nothing; the door only the screen’s lazy import', () => {
    const routes = sources.find(([f]) => f === 'routes.ts')[1];
    assert.ok(!/^import /m.test(routes));
    const door = sources.find(([f]) => f === 'door.ts')[1];
    assert.deepEqual([...door.matchAll(/^import .* from '([^']+)'/gm)].map((m) => m[1]), ['solid-js', '../app/chunks']);
    assert.ok(/import\('\.\/screen'\)/.test(door));
});
test('the member’s page and the guests’ carry only the addresses and a lazy import', () => {
    const page = read('../src/member/page.tsx');
    assert.ok(/import \{ searchAt \} from '\.\.\/search\/routes'/.test(page));
    assert.ok(/lazy\(patient\(\(\) => import\('\.\.\/search\/screen'\)/.test(page));
    assert.ok(!/from '\.\.\/search\/(?!routes)/.test(page));
    const resolved = read('../src/pages/resolved.tsx');
    assert.ok(/import\('\.\.\/search\/door'\)/.test(resolved));
    assert.ok(!/from '\.\.\/search\//.test(resolved), 'nothing of search loads with a takeover');
    const palette = read('../src/frame/palette.tsx');
    assert.ok(/import \{ searchPath \} from '\.\.\/search\/routes'/.test(palette));
});

console.log(`${passed} search tests passed`);
