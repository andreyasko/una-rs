// Threads (docs/web-member-threads.md): which address is which; how a page of
// messages, or of every group's threads, joins the ones shown; what stays of a
// deleted message; and a new channel's name in the API. Also reads
// the sources for the rules the screens keep: writes through api.ts alone, no
// markup but a message's body_html, nothing on a timer that asks.
//
//   node scripts/test-threads.mjs

import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { channelPath, channelsPath, threadPath, threadsAt } from '../src/threads/routes.ts';
import { allPath, emptied, further, joined, latest, newest, queryOf, readAhead, renewed, slugOf } from '../src/threads/model.ts';

let failed = 0;
function test(name, run) {
    try {
        run();
        console.log(`ok    ${name}`);
    } catch (e) {
        failed++;
        console.error(`FAIL  ${name}\n${e.stack ?? e}`);
        process.exitCode = 1;
    }
}

test('each address is its screen, and every other address is none', () => {
    assert.deepEqual(threadsAt('/groups/12/threads'), { kind: 'channels', group: '12' });
    assert.deepEqual(threadsAt('/groups/12/threads/'), { kind: 'channels', group: '12' });
    assert.deepEqual(threadsAt('/groups/12/threads/34'), { kind: 'channel', group: '12', channel: '34' });
    assert.deepEqual(threadsAt('/groups/12/threads/34/56'), { kind: 'thread', group: '12', channel: '34', message: '56' });
    assert.deepEqual(threadsAt('/threads'), { kind: 'all' });
    assert.deepEqual(threadsAt('/threads/'), { kind: 'all' });
    assert.deepEqual(threadsAt('/threads/new'), { kind: 'new' });
    assert.deepEqual(threadsAt('/threads/56'), { kind: 'message', message: '56' });
    for (const path of ['/', '/threadsx', '/threads/x', '/threads/1/2', '/threads/new/2', '/groups/12', '/groups/12/about', '/groups/x/threads', '/groups/12/threads/x', '/groups/12/threads/34/x', '/groups/12/threads/34/56/78', '/people/12/threads', '/groups/12345678901234567890/threads', 'groups/12/threads'])
        assert.equal(threadsAt(path), null, path);
});
test('the addresses it makes are ones it knows', () => {
    assert.equal(threadsAt(channelsPath('1')).kind, 'channels');
    assert.equal(threadsAt(channelPath('1', '2')).kind, 'channel');
    assert.equal(threadsAt(threadPath('1', '2', '3')).kind, 'thread');
});
test('the filters of the list are in its address, with a thread open too', () => {
    for (const query of [{ filter: 'all', group: null, words: '' }, { filter: 'unread', group: null, words: '' }, { filter: 'following', group: '12', words: 'где и когда?' }, { filter: 'all', group: '12', words: 'a&b' }])
        for (const message of [undefined, '56']) {
            const url = new URL(allPath(query, message), 'http://x');
            assert.deepEqual(queryOf(url.search), query);
            assert.equal(threadsAt(url.pathname).kind, message ? 'message' : 'all');
        }
    assert.equal(allPath({ filter: 'all', group: null, words: '' }), '/threads');
    assert.deepEqual(queryOf('?filter=other&group=x&q=+a+'), { filter: 'all', group: null, words: '' });
    assert.equal(queryOf(`?q=+${'й'.repeat(300)}`).words.length, 200);
});

const page = (ids, next = null) => ({ items: ids.map((id) => ({ id })), next_cursor: next });
test('messages stand in the order they were made, each once, ids compared as numbers', () => {
    assert.deepEqual(joined(['9', '10'], ['8', '10', '11']), ['8', '9', '10', '11']);
});
test('a channel read again takes what the page has and keeps what is older', () => {
    // 5 was deleted meanwhile and 7 came; 1 to 3 were read further back.
    assert.deepEqual(newest({ ids: ['1', '2', '3', '4', '5', '6'], next: 'older' }, page(['7', '6', '4'], 'c')), { ids: ['1', '2', '3', '4', '6', '7'], next: 'older' });
});
test('a channel with more news than a page holds starts again from the page', () => {
    assert.deepEqual(newest({ ids: ['1', '2', '3'], next: null }, page(['9', '8', '7'], 'c')), { ids: ['7', '8', '9'], next: 'c' });
});
test('a page that is the whole channel is the whole channel', () => {
    assert.deepEqual(newest({ ids: ['1', '2'], next: 'c' }, page([])), { ids: [], next: null });
    assert.deepEqual(newest({ ids: ['1', '2'], next: null }, page(['3', '2'])), { ids: ['2', '3'], next: null });
});
test('the last page of replies read again adds what came and drops what went', () => {
    assert.deepEqual(latest(['1', '2', '3', '4'], ['3', '5']), ['1', '2', '3', '5']);
    assert.deepEqual(latest(['1', '2'], []), ['1', '2']);
});


/** Threads by their ids, last answered at the second each has. */
const rows = (...of) => of.map(([id, second, unread = false]) => ({ id: String(id), active_at: `2026-12-31T10:00:${second}Z`, unread }));
const shownIds = (list) => list.items.map((t) => t.id).join();
const summaries = (items, next = null) => ({ items, next_cursor: next });
test('the first page of threads read again moves the ones answered, adds the new and keeps the older', () => {
    const shown = { items: rows([4, '40'], [3, '30'], [2, '20'], [1, '10']), next: 'older' };
    // 2 was answered, 5 is new, and the page ends at 3.
    const now = renewed(shown, summaries(rows([5, '50'], [2, '45'], [4, '40'], [3, '30']), 'c'));
    assert.equal(shownIds(now), '5,2,4,3,1');
    assert.equal(now.next, 'older');
});
test('a thread the page covers and no longer has is gone', () => {
    assert.equal(shownIds(renewed({ items: rows([4, '40'], [3, '30'], [2, '20'], [1, '10']), next: null }, summaries(rows([4, '40'], [2, '20']), 'c'))), '4,2,1');
    assert.equal(shownIds(renewed({ items: rows([2, '20'], [1, '10']), next: 'c' }, summaries(rows([2, '20'])))), '2');
});
test('more news than a page holds starts the list again', () => {
    const now = renewed({ items: rows([2, '20'], [1, '10']), next: null }, summaries(rows([9, '59'], [8, '58']), 'c'));
    assert.deepEqual([shownIds(now), now.next], ['9,8', 'c']);
});
test('a thread read here stays read until it is answered again, whatever the server had heard', () => {
    const at = (active_at, unread = true) => ({ active_at, unread });
    assert.equal(readAhead(at('2026-12-31T10:00:00.12Z'), undefined), false);
    assert.equal(readAhead(at('2026-12-31T10:00:00.12Z'), '2026-12-31T10:00:00.12Z'), true);
    assert.equal(readAhead(at('2026-12-31T10:00:00.123Z'), '2026-12-31T10:00:00.12Z'), false);
    assert.equal(readAhead(at('2026-12-31T10:00:00.12Z', false), '2026-12-31T10:00:00.12Z'), false);
});
test('times are compared as finely as una-rs sends them', () => {
    const shown = { items: rows([1, '10.123456'], [2, '10.123455']), next: 'older' };
    assert.equal(shownIds(renewed(shown, summaries(rows([1, '10.123456']), 'c'))), '1,2');
    assert.equal(shownIds(renewed({ items: rows([1, '10']), next: null }, summaries(rows([3, '10.5'], [1, '10']), 'c'))), '3,1');
    assert.equal(shownIds(renewed({ items: [], next: null }, summaries(rows([10, '10'], [9, '10'])))), '10,9');
});
test('a thread opened from Unread stays in it as read until the list is chosen again', () => {
    const shown = { items: rows([3, '30', true], [2, '20', true], [1, '10', true]), next: null };
    const now = renewed(shown, summaries(rows([3, '30', true], [1, '10', true])), new Set(['2']));
    assert.deepEqual(now.items.map((t) => [t.id, t.unread]), [['3', true], ['2', false], ['1', true]]);
    // It was answered again: it is as the page has it.
    assert.equal(renewed(shown, summaries(rows([2, '40', true])), new Set(['2'])).items[0].unread, true);
});
test('the next page adds each thread once', () => {
    const now = further({ items: rows([3, '30'], [2, '20']), next: 'c' }, summaries(rows([2, '15'], [1, '10'])));
    assert.deepEqual([shownIds(now), now.next], ['3,2,1', null]);
});

test('a deleted message leaves its place only while there are replies under it', () => {
    const said = { id: '1', replies: 2, message: { body_html: '<p>x</p>' } };
    assert.deepEqual(emptied(said), { id: '1', replies: 2, message: null });
    assert.equal(emptied({ ...said, replies: 0 }), null);
});

test("a channel's name in the API is one una-rs takes", () => {
    const cases = [
        ['General', 1, 'general'],
        ['  Release  notes! ', 1, 'release-notes'],
        ['Café Déjà', 1, 'cafe-deja'],
        ['Общее', 1, 'channel'],
        ['Общее', 3, 'channel-3'],
        ['Q&A', 2, 'q-a-2'],
        ['x'.repeat(80), 20, `${'x'.repeat(50)}-20`],
        [`${'a'.repeat(49)} b`, 1, 'a'.repeat(49)],
    ];
    for (const [name, nth, slug] of cases) {
        assert.equal(slugOf(name, nth), slug, name);
        assert.match(slugOf(name, nth), /^[a-z0-9](?:[a-z0-9-]{0,58}[a-z0-9])?$/);
    }
});

test('the screens keep their rules', () => {
    const dir = new URL('../src/threads/', import.meta.url);
    for (const file of readdirSync(dir).filter((f) => /\.tsx?$/.test(f))) {
        const source = readFileSync(new URL(file, dir), 'utf8').replace(/\/\*[\s\S]*?\*\/|\/\/.*$/gm, '');
        assert.ok(!/setInterval/.test(source), `${file} asks on a timer`);
        if (file !== 'api.ts') assert.ok(!/from '\.\.\/app\/send'/.test(source), `${file} writes past api.ts`);
        for (const [, html] of source.matchAll(/innerHTML=\{([^}]*)\}/g)) assert.equal(html, 'props.said.body_html', file);
    }
});

if (failed) console.error(`${failed} failed`);
