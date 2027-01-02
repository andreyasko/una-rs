// The messenger (docs/web-member-messenger.md): which address is which; the
// inbox's merge of a page, a held change, a change not held and a tombstone,
// ordered by the last message; where the "new messages" line goes and where a
// conversation opens; the read marker's rule; a pending message's states and
// its replacement by the answer; hints for another conversation ignored and
// what each hint asks for; the composer's bodies; runs, days and Seen; the
// details' tabs, the Mentions filter, who may change a group, `@` past the
// first page and a refused message given back (4i). Also
// reads the messenger's sources for the review's rules: no blocks/ import, no
// markup but a message's body_html, writes through api.ts alone, nothing on a
// timer that asks.
//
//   node scripts/test-messages.mjs

import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { answers } from '../src/app/gate.ts';
import {
    addPage,
    byNewest,
    clearedTo,
    cmpId,
    deleted,
    detailsMay,
    enterSends,
    firstUnread,
    fits,
    giveBack,
    idle,
    lastBy,
    layout,
    lost,
    mentionable,
    merge,
    messageBody,
    nameParts,
    openAt,
    plan,
    readFrom,
    putChanged,
    readNow,
    seenAt,
    settled,
    startBody,
    takeOut,
    toRead,
} from '../src/messages/model.ts';
import { conversationPath, detailsPath, inboxPath, messageIn, messagesAt, newPath } from '../src/messages/routes.ts';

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

const profile = (id, name = `P${id}`) => ({ id, display_name: name, handle: `p${id}`, avatar: null });
const conv = (id, at, more = {}) => ({
    id,
    kind: 'direct',
    title: null,
    members: [profile('2', 'Bo Lee'), profile('1', 'Ana')],
    member_count: 2,
    last_message: at ? { id: `${id}9`, author_id: '2', text: 'hi', created_at: at, deleted: false } : null,
    unread: 0,
    mentions: 0,
    context: null,
    other_read_message_id: null,
    viewer: { role: 'member', muted: false, starred: false, last_read_message_id: null, cleared_message_id: null, can_send: true, send_refusal: null },
    created_at: '2026-11-01T00:00:00Z',
    updated_at: '2026-11-01T00:00:00Z',
    version: `v${id}`,
    ...more,
});
const msg = (id, author, at = '2026-11-20T10:00:00Z', more = {}) => ({
    id,
    conversation_id: '5',
    author: author ? profile(author) : null,
    body_html: `<p>${id}</p>`,
    text: id,
    reply_to: null,
    media: [],
    reactions: [],
    mentions: [],
    created_at: at,
    edited_at: null,
    deleted: false,
    viewer: { can_edit: author === '1', can_delete: author === '1', saved: false },
    ...more,
});

// ---------- Addresses ----------
test('every address under /messages is the messenger’s, and no other', () => {
    assert.deepEqual(messagesAt('/messages'), { kind: 'inbox', filter: 'all', q: '' });
    assert.deepEqual(messagesAt('/messages/', '?filter=unread'), { kind: 'inbox', filter: 'unread', q: '' });
    assert.deepEqual(messagesAt('/messages', '?filter=starred'), { kind: 'inbox', filter: 'starred', q: '' });
    assert.deepEqual(messagesAt('/messages', '?filter=saved'), { kind: 'inbox', filter: 'all', q: '' });
    assert.deepEqual(messagesAt('/messages/search', '?q=%20Bo%20'), { kind: 'inbox', filter: 'all', q: 'Bo' });
    assert.deepEqual(messagesAt('/messages/new', '?to=7&to=x&to=8'), { kind: 'new', to: ['7', '8'] });
    assert.deepEqual(messagesAt('/messages/saved'), { kind: 'saved' });
    assert.deepEqual(messagesAt('/messages/12'), { kind: 'conversation', id: '12' });
    assert.deepEqual(messagesAt('/messages', '?filter=mentions'), { kind: 'inbox', filter: 'mentions', q: '' });
    assert.deepEqual(messagesAt('/messages/12/details'), { kind: 'details', id: '12', tab: 'about', q: '' });
    assert.deepEqual(messagesAt('/messages/12/details', '?tab=search&q=%20maps%20'), { kind: 'details', id: '12', tab: 'search', q: 'maps' });
    assert.deepEqual(messagesAt('/messages/12/details', '?tab=saved&q=maps'), { kind: 'details', id: '12', tab: 'saved', q: '' });
    assert.deepEqual(messagesAt('/messages/12/details', '?tab=nope'), { kind: 'details', id: '12', tab: 'about', q: '' });
    for (const path of ['/messenger', '/messagesx', '/messages/abc', '/messages/12/x', '/messages/new/1', '/', '/posts/1', '/messages/12/details/x']) assert.equal(messagesAt(path), null, path);
});
test('ids are numbers, so new, saved and search never clash with one', () => {
    assert.equal(messagesAt('/messages/new').kind, 'new');
    assert.equal(messagesAt('/messages/saved').kind, 'saved');
    assert.equal(messagesAt('/messages/1234567890123456789').kind, 'conversation');
    assert.equal(messagesAt('/messages/12345678901234567890'), null);
});
test('the addresses the app makes are the ones it reads', () => {
    assert.equal(conversationPath('12'), '/messages/12');
    assert.equal(conversationPath('12', '34'), '/messages/12#message-34');
    assert.equal(inboxPath(), '/messages');
    assert.equal(inboxPath('unread'), '/messages?filter=unread');
    assert.equal(inboxPath('all', 'a b'), '/messages/search?q=a%20b');
    assert.equal(newPath(['7']), '/messages/new?to=7');
    assert.equal(inboxPath('mentions'), '/messages?filter=mentions');
    assert.equal(detailsPath('12'), '/messages/12/details');
    assert.equal(detailsPath('12', 'saved'), '/messages/12/details?tab=saved');
    assert.equal(detailsPath('12', 'search'), '/messages/12/details?tab=search');
    assert.equal(detailsPath('12', 'search', 'a&b', '34'), '/messages/12/details?tab=search&q=a%26b#message-34');
    for (const [tab, q] of [['search', 'a&b'], ['saved', ''], ['about', '']]) {
        const u = new URL('http://x' + detailsPath('12', tab, q, '34'));
        assert.deepEqual(messagesAt(u.pathname, u.search), { kind: 'details', id: '12', tab, q });
        assert.equal(messageIn(u.hash), '34');
    }
    assert.equal(messageIn('#message-34'), '34');
    assert.equal(messageIn('#comment-34'), null);
    assert.equal(messageIn('#message-'), null);
    const q = new URL('http://x' + newPath(['7', '8']));
    assert.deepEqual(messagesAt(q.pathname, q.search), { kind: 'new', to: ['7', '8'] });
});
test('the gate’s default list answers the messenger’s addresses', () => {
    const toml = readFileSync(new URL('../../una.example.toml', import.meta.url), 'utf8');
    const lib = readFileSync(new URL('../../crates/una-web/src/lib.rs', import.meta.url), 'utf8');
    const routes = [...lib.slice(lib.indexOf('pub const MEMBER_ROUTES')).split('];')[0].matchAll(/"([^"]+)"/g)].map((m) => m[1]);
    for (const path of ['/messages', '/messages/new', '/messages/saved', '/messages/search', '/messages/12', '/messages/12/details']) {
        assert.ok(answers(routes, path), path);
        assert.ok(toml.includes(`"${routes.find((r) => answers([r], path))}"`), `una.example.toml lacks the pattern for ${path}`);
    }
    assert.ok(!answers(routes, '/messages/12/elsewhere'));
});

// ---------- Ids ----------
test('ids compare as the numbers they are', () => {
    assert.ok(cmpId('9', '10') < 0);
    assert.ok(cmpId('10', '9') > 0);
    assert.equal(cmpId('123', '123'), 0);
    assert.ok(cmpId('9007199254740993', '9007199254740992') > 0);
});

// ---------- The inbox ----------
test('the inbox is newest first by the last message, then by id', () => {
    const list = [conv('1', '2026-11-20T10:00:00Z'), conv('2', '2026-11-21T10:00:00Z'), conv('3', null, { created_at: '2026-11-22T00:00:00Z' })].sort(byNewest);
    assert.deepEqual(list.map((c) => c.id), ['3', '2', '1']);
});
test('a page joins below, without repeats', () => {
    const inbox = { items: [conv('2', '2026-11-21T10:00:00Z')], more: true };
    const next = addPage(inbox, [conv('2', '2026-11-21T10:00:00Z'), conv('1', '2026-11-20T10:00:00Z')], false);
    assert.deepEqual(next.items.map((c) => c.id), ['2', '1']);
    assert.equal(next.more, false);
});
test('a held row is replaced and moves to the top with a new message', () => {
    const inbox = { items: [conv('2', '2026-11-21T10:00:00Z'), conv('1', '2026-11-20T10:00:00Z')], more: false };
    const next = putChanged(inbox, conv('1', '2026-11-22T10:00:00Z', { unread: 1, version: 'v1b' }), 'all');
    assert.deepEqual(next.items.map((c) => c.id), ['1', '2']);
    assert.equal(next.items[0].unread, 1);
});
test('a change not shown is put in place among the rows shown, and left for its page below them', () => {
    const inbox = { items: [conv('3', '2026-11-22T10:00:00Z'), conv('2', '2026-11-21T10:00:00Z')], more: true };
    const between = putChanged(inbox, conv('9', '2026-11-21T12:00:00Z'), 'all');
    assert.deepEqual(between.items.map((c) => c.id), ['3', '9', '2']);
    const below = putChanged(inbox, conv('8', '2026-11-01T10:00:00Z'), 'all');
    assert.equal(below, inbox);
    // Everything is shown: it goes at the end.
    const all = putChanged({ ...inbox, more: false }, conv('8', '2026-11-01T10:00:00Z'), 'all');
    assert.deepEqual(all.items.map((c) => c.id), ['3', '2', '8']);
});
test('a filtered inbox takes in only what fits, and keeps a row shown that no longer does', () => {
    const inbox = { items: [conv('2', '2026-11-21T10:00:00Z', { unread: 2 })], more: false };
    assert.equal(putChanged(inbox, conv('7', '2026-11-22T10:00:00Z'), 'unread'), inbox);
    assert.deepEqual(putChanged(inbox, conv('7', '2026-11-22T10:00:00Z', { unread: 1 }), 'unread').items.map((c) => c.id), ['7', '2']);
    assert.equal(putChanged(inbox, conv('2', '2026-11-21T10:00:00Z', { unread: 0 }), 'unread').items[0].unread, 0);
    assert.ok(fits(conv('1', null, { viewer: { ...conv('1').viewer, starred: true } }), 'starred'));
    assert.ok(!fits(conv('1', null), 'starred'));
});
test('a tombstone takes the row out', () => {
    const inbox = { items: [conv('2', '2026-11-21T10:00:00Z'), conv('1', '2026-11-20T10:00:00Z')], more: false };
    assert.deepEqual(takeOut(inbox, '2').items.map((c) => c.id), ['1']);
});
test('read now: the row says nothing unread and the marker is the last message', () => {
    const c = readNow(conv('1', '2026-11-20T10:00:00Z', { unread: 3, mentions: 1 }));
    assert.equal(c.unread, 0);
    assert.equal(c.mentions, 0);
    assert.equal(c.viewer.last_read_message_id, '19');
});
test('a conversation is named by its title, else its other members, three of them and how many more', () => {
    assert.deepEqual(nameParts(conv('1', null), '1'), { title: null, names: ['Bo Lee'], more: 0 });
    assert.deepEqual(nameParts(conv('1', null, { kind: 'group', title: 'Crew' }), '1'), { title: 'Crew', names: [], more: 0 });
    const big = conv('1', null, { kind: 'group', members: ['2', '3', '4', '5', '1'].map((id) => profile(id)), member_count: 9 });
    assert.deepEqual(nameParts(big, '1'), { title: null, names: ['P2', 'P3', 'P4'], more: 5 });
});
test('the excerpt says who wrote it: You, a group member by first name, nobody in a direct one', () => {
    assert.deepEqual(lastBy(conv('1', '2026-11-20T10:00:00Z', { last_message: { id: '1', author_id: '1', text: 'x', created_at: '2026-11-20T10:00:00Z', deleted: false } }), '1'), { kind: 'me' });
    assert.equal(lastBy(conv('1', '2026-11-20T10:00:00Z'), '1'), null);
    assert.deepEqual(lastBy(conv('1', '2026-11-20T10:00:00Z', { kind: 'group' }), '1'), { kind: 'member', name: 'Bo' });
});

// ---------- A conversation ----------
test('messages merge in order, each once, the newer copy winning', () => {
    const shown = [msg('10', '2'), msg('12', '1')];
    const next = merge(shown, [msg('11', '2'), { ...msg('12', '1'), text: 'edited' }, msg('9', '2')]);
    assert.deepEqual(next.map((m) => m.id), ['9', '10', '11', '12']);
    assert.equal(next[3].text, 'edited');
    assert.equal(merge(shown, []), shown);
});
test('a deleted message is a tombstone where it was; a cleared history keeps what came after', () => {
    const shown = [msg('10', '1'), msg('11', '2')];
    const gone = deleted(shown, '10');
    assert.equal(gone[0].deleted, true);
    assert.equal(gone[0].body_html, '');
    assert.equal(gone[0].viewer.can_edit, false);
    assert.deepEqual(clearedTo(shown, '10').map((m) => m.id), ['11']);
});
test('the first unread is after the marker and not the viewer’s own; it opens there with the line', () => {
    const shown = [msg('10', '2'), msg('11', '1'), msg('12', '2'), msg('13', '2', undefined, { deleted: true })];
    assert.equal(firstUnread(shown, '10', '1'), '12');
    assert.equal(firstUnread(shown, null, '1'), '10');
    assert.equal(firstUnread(shown, '12', '1'), null);
    assert.deepEqual(openAt(null, '12'), { at: '12', line: true });
    assert.deepEqual(openAt('11', '12'), { at: '11', line: false });
    assert.deepEqual(openAt(null, null), { at: null, line: false });
});
test('the read marker is posted for the newest in view, shown and focused, once', () => {
    const base = { newest: '12', inView: true, visible: true, focused: true, marker: '10', posted: null };
    assert.equal(toRead(base), '12');
    assert.equal(toRead({ ...base, inView: false }), null);
    assert.equal(toRead({ ...base, visible: false }), null);
    assert.equal(toRead({ ...base, focused: false }), null);
    assert.equal(toRead({ ...base, marker: '12' }), null);
    assert.equal(toRead({ ...base, posted: '12' }), null);
    assert.equal(toRead({ ...base, newest: null }), null);
});
test('a pending message leaves once its answer came, whichever came first', () => {
    const pending = [{ key: 'a', state: 'sending' }, { key: 'b', state: 'failed' }];
    assert.deepEqual(settled(pending, 'a').map((p) => p.key), ['b']);
    assert.deepEqual(settled(pending, 'x'), pending);
    // The stream brought the message first: merged once by id when the answer comes too.
    const shown = merge([msg('10', '2')], [msg('11', '1')]);
    assert.deepEqual(merge(shown, [msg('11', '1')]).map((m) => m.id), ['10', '11']);
});
test('a write lost on the way is tried again; a refusal is said', () => {
    assert.ok(lost('network'));
    assert.ok(lost('internal'));
    assert.ok(!lost('admins_only'));
    assert.ok(!lost('rate_limited'));
});

// ---------- Hints ----------
test('what arrived out of order is read from before the first of it', () => {
    const shown = [{ id: '9' }, { id: '10' }, { id: '12' }, { id: '14' }];
    assert.equal(readFrom(shown, []), '14');
    assert.equal(readFrom(shown, ['15']), '14');
    assert.equal(readFrom(shown, ['13', '11', '15']), '10');
    assert.equal(readFrom(shown, ['8']), null);
    assert.equal(readFrom([], ['8']), null);
});
const f = (type, data) => ({ type, data: { conversation_id: '5', ...data } });
test('hints for another conversation are left alone', () => {
    const p = plan([{ type: 'messages.created', data: { conversation_id: '6', message_id: '1', author_id: '2' } }], '5', new Set(), '1');
    assert.ok(idle(p));
});
test('a burst asks once a kind: one read of what is newer, each message shown read again once', () => {
    const shown = new Set(['10', '11']);
    const p = plan(
        [
            f('messages.created', { message_id: '12', author_id: '2' }),
            f('messages.created', { message_id: '13', author_id: '1' }),
            f('messages.updated', { message_id: '10' }),
            f('messages.reacted', { message_id: '10' }),
            f('messages.reacted', { message_id: '99' }),
            f('messages.deleted', { message_id: '11' }),
            f('messages.reacted', { message_id: '11' }),
            f('messages.typing', { profile_id: '2' }),
            f('messages.typing', { profile_id: '2' }),
            f('messages.typing', { profile_id: '1' }),
            f('messages.read', { profile_id: '2', message_id: '11' }),
            f('messages.cleared', { message_id: '9' }),
            f('messages.cleared', { message_id: '10' }),
            f('messages.saved', { message_id: '10', saved: true }),
        ],
        '5',
        shown,
        '1',
    );
    assert.equal(p.newer, true);
    assert.deepEqual(p.created, ['12', '13']);
    assert.deepEqual(p.again, ['10']);
    assert.deepEqual(p.deleted, ['11']);
    assert.deepEqual(p.typing, ['2']);
    assert.deepEqual(p.read, [{ profile: '2', message: '11' }]);
    assert.equal(p.cleared, '10');
    assert.deepEqual(p.saved, [{ message: '10', saved: true }]);
    assert.deepEqual(p.arrivedFrom, ['2']);
});

// ---------- Seen, runs and days ----------
test('Seen goes under the viewer’s newest message the other read, in direct conversations only', () => {
    const shown = [msg('10', '1'), msg('11', '2'), msg('12', '1'), msg('13', '1')];
    assert.equal(seenAt(shown, { kind: 'direct', other_read_message_id: '12' }, '1'), '12');
    assert.equal(seenAt(shown, { kind: 'direct', other_read_message_id: '9' }, '1'), null);
    assert.equal(seenAt(shown, { kind: 'group', other_read_message_id: '13' }, '1'), null);
    assert.equal(seenAt(shown, { kind: 'direct', other_read_message_id: null }, '1'), null);
});
test('runs of one author within five minutes join; a day starts with its divider', () => {
    const day = (iso) => iso.slice(0, 10);
    const shown = [
        msg('1', '2', '2026-11-20T10:00:00Z'),
        msg('2', '2', '2026-11-20T10:04:00Z'),
        msg('3', '2', '2026-11-20T10:10:00Z'),
        msg('4', '1', '2026-11-20T10:11:00Z'),
        msg('5', '1', '2026-11-21T09:00:00Z'),
    ];
    assert.deepEqual(layout(shown, day), [
        { first: true, day: '2026-11-20' },
        { first: false, day: null },
        { first: true, day: null },
        { first: true, day: null },
        { first: true, day: '2026-11-21' },
    ]);
});

// ---------- Stage 4i ----------
test('the Mentions filter holds conversations with unread mentions, the others as before', () => {
    const plain = conv('1', '2026-11-20T10:00:00Z', { unread: 2 });
    const named = conv('2', '2026-11-20T11:00:00Z', { unread: 1, mentions: 1 });
    assert.ok(!fits(plain, 'mentions'));
    assert.ok(fits(named, 'mentions'));
    assert.ok(fits(plain, 'unread') && fits(named, 'all') && !fits(plain, 'starred'));
    // A change that brings a mention puts the row into a Mentions inbox; one without leaves it out.
    assert.deepEqual(putChanged({ items: [], more: false }, named, 'mentions').items.map((c) => c.id), ['2']);
    assert.deepEqual(putChanged({ items: [], more: false }, plain, 'mentions').items, []);
});
test('details: a group’s owner renames, adds and removes; everyone leaves, a talk’s chat, a direct one hides', () => {
    const owner = { kind: 'group', context: null, viewer: { role: 'owner' } };
    assert.deepEqual(detailsMay(owner), { rename: true, add: true, remove: true, leave: 'leave' });
    assert.deepEqual(detailsMay(owner, true), { rename: false, add: false, remove: false, leave: 'leave' });
    assert.deepEqual(detailsMay({ ...owner, viewer: { role: 'member' } }), { rename: false, add: false, remove: false, leave: 'leave' });
    assert.deepEqual(detailsMay({ kind: 'group', context: { kind: 'group', id: '9' }, viewer: { role: 'member' } }), { rename: false, add: false, remove: false, leave: 'leave_chat' });
    assert.deepEqual(detailsMay({ kind: 'direct', context: null, viewer: { role: 'member' } }), { rename: false, add: false, remove: false, leave: 'hide' });
});
test('`@` offers members past the first page: by handle’s start or name, never the viewer, each once, eight at most', () => {
    const people = Array.from({ length: 120 }, (_, i) => profile(String(i + 1), `Member ${i + 1}`));
    people.push(profile('77', 'Member 77'));
    assert.deepEqual(mentionable(people, 'p11', '1').map((p) => p.id), ['11', '110', '111', '112', '113', '114', '115', '116']);
    assert.deepEqual(mentionable(people, 'member 120', '1').map((p) => p.id), ['120']);
    assert.ok(!mentionable(people, '', '1').some((p) => p.id === '1'));
    assert.equal(mentionable(people, 'member 77', null).length, 1);
    assert.equal(mentionable(people, 'nobody', null).length, 0);
});
test('a refused message gives back its words, files and reply to change and send again', () => {
    const replyTo = msg('3', '2');
    const media = [{ id: 'm1', original_name: 'a.png' }];
    assert.deepEqual(giveBack({ key: 'k', state: 'refused', code: 'too_long', text: '<p>long</p>', media, reply_to: replyTo, at: '' }), { html: '<p>long</p>', media, replyTo });
});

// ---------- What a write sends ----------
test('a message’s body: its text, its uploads in order, what it replies to; nothing empty', () => {
    assert.deepEqual(messageBody('<p>hi</p>', ['m1', 'm2'], '9'), { text: '<p>hi</p>', media_ids: ['m1', 'm2'], reply_to_id: '9' });
    assert.deepEqual(messageBody('  ', ['m1'], null), { media_ids: ['m1'] });
    assert.equal(messageBody('x', Array.from({ length: 12 }, (_, i) => `m${i}`), null).media_ids.length, 10);
});
test('a new conversation’s body: the people once each, a name only for a group, the first message', () => {
    assert.deepEqual(startBody(['7', '7'], 'Crew', '<p>hi</p>', []), { member_ids: ['7'], text: '<p>hi</p>' });
    assert.deepEqual(startBody(['7', '8'], ' Crew ', '', ['m']), { member_ids: ['7', '8'], title: 'Crew', media_ids: ['m'] });
});
test('Enter sends on a keyboard, Shift+Enter and touch make a new line', () => {
    assert.ok(enterSends({ key: 'Enter', shiftKey: false }, false));
    assert.ok(!enterSends({ key: 'Enter', shiftKey: true }, false));
    assert.ok(!enterSends({ key: 'Enter', shiftKey: false }, true));
    assert.ok(!enterSends({ key: 'Enter', shiftKey: false, isComposing: true }, false));
    assert.ok(!enterSends({ key: 'a', shiftKey: false }, false));
});

// ---------- The sources ----------
const dir = fileURLToPath(new URL('../src/messages/', import.meta.url));
const sources = readdirSync(dir)
    .filter((f) => /\.tsx?$/.test(f))
    .map((f) => [f, readFileSync(dir + f, 'utf8')]);
test('the messenger imports nothing of the guests’ blocks', () => {
    for (const [f, src] of sources) assert.ok(!/from '\.\.\/blocks\//.test(src), f);
});
test('no markup from the API but a message’s sanitized body_html, set in message.tsx alone', () => {
    for (const [f, src] of sources) {
        const sets = src.match(/\.innerHTML\s*=\s*([^;\n]+)/g) ?? [];
        if (f === 'message.tsx') assert.deepEqual(sets, ['.innerHTML = m().body_html'], f);
        else assert.equal(sets.length, 0, f);
        assert.ok(!/outerHTML|insertAdjacentHTML|innerHTML=\{/.test(src), f);
    }
});
test('nothing is asked for on a timer', () => {
    for (const [f, src] of sources) assert.ok(!/setInterval/.test(src), f);
});
test('every write goes through messages/api.ts, and it through app/send.ts but typing', () => {
    for (const [f, src] of sources) {
        if (f === 'api.ts') continue;
        assert.ok(!/\bfetch\(/.test(src), `${f} calls fetch`);
        assert.ok(!/from '\.\.\/app\/send'/.test(src), `${f} writes by itself`);
    }
    const api = sources.find(([f]) => f === 'api.ts')[1];
    assert.equal((api.match(/\bfetch\(/g) ?? []).length, 1, 'one fetch: typing');
});
test('the member’s page carries only the addresses and the lazy import', () => {
    const page = readFileSync(new URL('../src/member/page.tsx', import.meta.url), 'utf8');
    assert.ok(/import \{ messagesAt \} from '\.\.\/messages\/routes'/.test(page));
    assert.ok(/const messenger = \(\) => import\('\.\.\/messages\/messenger'\);/.test(page));
    assert.ok(/lazy\(patient\(\(\) => messenger\(\)/.test(page), 'the messenger is lazy');
    assert.ok(/addEventListener\('pointerover', warmMessenger/.test(page), 'and warmed on intent');
    assert.ok(!/from '\.\.\/messages\/(?!routes)/.test(page));
    const routes = sources.find(([f]) => f === 'routes.ts')[1];
    assert.ok(!/^import /m.test(routes), 'routes.ts imports nothing');
});

console.log(`${passed} messages tests passed`);
