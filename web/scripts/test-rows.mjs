// Row actions (docs/web-frame.md, "Row actions"), in Node (type stripping):
// what a press of each action sends, what it shows before una-rs answers
// and what the answer settles, which actions are buttons on a row and
// which are in its menu. Also reads the server's declarations: every state
// an action is declared with is one this client performs, and each is
// worded in English and Russian; and src/rows/'s sources: every write
// through app/send.ts, nothing of the guests' blocks imported.
//
//   node scripts/test-rows.mjs

import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const r = await import('../src/rows/logic.ts');
const root = (path) => fileURLToPath(new URL(`../../${path}`, import.meta.url));

let passed = 0;
function test(name, fn) {
    try {
        fn();
        passed++;
    } catch (e) {
        process.exitCode = 1;
        console.error(`FAIL  ${name}\n${e.stack}`);
    }
}

const action = (name, state, pressed = null) => ({ action: name, state, label_key: `row_action.${name}.${state}`, named_key: `row_action.${name}.${state}.named`, icon: 'x', pressed });

// ---------- What a press sends, shows and settles ----------
test('follow is a toggle on the profile’s follow', () => {
    const on = r.step('graph.follow', 'follow', '12');
    assert.deepEqual([on.method, on.path, on.guess, on.settle(undefined)], ['POST', '/profiles/12/follow', 'following', 'following']);
    const off = r.step('graph.follow', 'following', '12');
    assert.deepEqual([off.method, off.path, off.guess], ['DELETE', '/profiles/12/follow', 'follow']);
});
test('a friend request shows as sent, and becomes friends when the other had asked first', () => {
    const add = r.step('graph.friend', 'add', '7');
    assert.deepEqual([add.method, add.path, add.guess], ['POST', '/profiles/7/friend', 'requested']);
    assert.equal(add.settle({ status: 'requested' }), 'requested');
    assert.equal(add.settle({ status: 'friends' }), 'friends');
    assert.equal(r.step('graph.friend', 'requested', '7').method, 'DELETE');
    assert.equal(r.step('graph.friend', 'accept', '7').guess, 'friends');
    const end = r.step('graph.friend', 'friends', '7');
    assert.deepEqual([end.method, end.ask, end.guess], ['DELETE', 'unfriend', 'add'], 'ending a friendship asks first');
});
test('dismissing takes the row out of the list', () => {
    const d = r.step('identity.dismiss', 'dismiss', '5');
    assert.deepEqual([d.method, d.path, d.guess, d.settle(undefined)], ['POST', '/profiles/5/dismiss', 'gone', 'gone']);
});
test('joining leaves the row in the group; asking shows the request, which una-rs may answer as joined', () => {
    const join = r.step('groups.join', 'join', '9');
    assert.deepEqual([join.method, join.path, join.body, join.guess], ['POST', '/groups/9/membership', {}, null]);
    assert.equal(join.settle({ status: 'active' }), null);
    assert.equal(join.settle({ status: 'pending' }), 'requested');
    const ask = r.step('groups.join', 'ask', '9');
    assert.equal(ask.guess, 'requested');
    assert.equal(ask.settle({ status: 'pending' }), 'requested');
    assert.equal(ask.settle({ status: 'active' }), null, 'an invitation let them in');
    assert.deepEqual([r.step('groups.join', 'requested', '9').method, r.step('groups.join', 'requested', '9').guess], ['DELETE', 'ask']);
    assert.equal(r.step('groups.join', 'accept', '9').settle({ status: 'active' }), null);
});
test('an id is a path segment, never more', () => {
    assert.equal(r.step('graph.follow', 'follow', '1/../admin').path, '/profiles/1%2F..%2Fadmin/follow');
});
test('an action or a state this client doesn’t know is nothing', () => {
    assert.equal(r.step('messages.write', 'write', '1'), null);
    assert.equal(r.step('graph.follow', 'muted', '1'), null);
});

// ---------- Words for a state shown before the answer ----------
test('a state shown early is worded as una-rs words it, pressed where it is a toggle that is on', () => {
    const s = r.shown(action('graph.follow', 'follow', false), 'following');
    assert.deepEqual([s.state, s.label_key, s.named_key, s.pressed], ['following', 'row_action.graph.follow.following', 'row_action.graph.follow.following.named', true]);
    assert.equal(r.shown(action('graph.friend', 'add'), 'requested').pressed, true);
    assert.equal(r.shown(action('graph.friend', 'requested', true), 'add').pressed, null);
    assert.equal(r.shown(action('groups.join', 'ask'), 'requested').pressed, true);
});

// ---------- Buttons and the menu ----------
test('two actions are buttons; three or more, the first is a button and the rest are in the menu', () => {
    const f = action('graph.follow', 'follow');
    const d = action('identity.dismiss', 'dismiss');
    const a = action('graph.friend', 'add');
    assert.deepEqual(r.split([], '1'), { inline: [], menu: [] });
    assert.deepEqual(r.split([f], '1'), { inline: [f], menu: [] });
    assert.deepEqual(r.split([f, d], '1'), { inline: [f, d], menu: [] });
    assert.deepEqual(r.split([a, d, f], '1'), { inline: [a], menu: [d, f] });
    const unknown = action('messages.write', 'write');
    assert.deepEqual(r.split([unknown, f, d], '1'), { inline: [f, d], menu: [] }, 'an unknown one isn’t counted');
});

test('a discussion row’s actions write to the discussion and its content; edit, delete and report are the client’s', () => {
    const fav = r.step('social.favorite', 'favorite', '3');
    assert.deepEqual([fav.method, fav.path, fav.guess], ['PUT', '/content/3/favorite', 'favorited']);
    assert.equal(r.step('social.favorite', 'favorited', '3').method, 'DELETE');
    assert.deepEqual([r.step('discussions.subscribe', 'subscribe', '3').method, r.step('discussions.subscribe', 'subscribe', '3').path], ['PUT', '/discussions/3/subscription']);
    const read = r.step('discussions.mark_read', 'mark_read', '3');
    assert.deepEqual([read.method, read.path, read.body, read.guess], ['PUT', '/discussions/3/read', {}, null], 'read, it is nothing left to mark');
    for (const [name, off, on] of [['discussions.resolve', 'resolve', 'resolved'], ['discussions.pin', 'pin', 'pinned'], ['discussions.lock', 'lock', 'locked']]) {
        const go = r.step(name, off, '3');
        const back = r.step(name, on, '3');
        assert.deepEqual([go.method, go.guess, back.method, back.guess], ['POST', on, 'DELETE', off], name);
        assert.equal(r.shown(action(name, off), on).pressed, true);
    }
    for (const local of ['social.edit', 'social.delete', 'social.report']) {
        assert.equal(r.step(local, local.split('.')[1], '3'), null);
        assert.ok(r.LOCAL.includes(local));
    }
});

test('featuring an item is a toggle on the content’s featured mark', () => {
    const on = r.step('social.feature', 'feature', '4');
    assert.deepEqual([on.method, on.path, on.guess, on.settle(undefined)], ['PUT', '/content/4/featured', 'featured', 'featured']);
    const off = r.step('social.feature', 'featured', '4');
    assert.deepEqual([off.method, off.path, off.guess], ['DELETE', '/content/4/featured', 'feature']);
    assert.equal(r.shown(action('social.feature', 'feature', false), 'featured').pressed, true);
    assert.equal(r.shown(action('social.feature', 'featured', true), 'feature').pressed, false);
});
test('going to an event says going, and taking it back withdraws the answer', () => {
    const go = r.step('events.rsvp', 'attend', '8');
    assert.deepEqual([go.method, go.path, go.body, go.guess, go.settle(undefined)], ['PUT', '/events/8/rsvp', { status: 'going' }, 'attending', 'attending']);
    const back = r.step('events.rsvp', 'attending', '8');
    assert.deepEqual([back.method, back.path, back.body, back.guess], ['DELETE', '/events/8/rsvp', undefined, 'attend']);
    const s = r.shown(action('events.rsvp', 'attend', false), 'attending');
    assert.deepEqual([s.label_key, s.named_key, s.pressed], ['row_action.events.rsvp.attending', 'row_action.events.rsvp.attending.named', true]);
});

// ---------- What the server declares ----------
const declared = [];
for (const file of ['crates/una-graph/src/rows.rs', 'crates/una-identity/src/row_actions.rs', 'modules/groups/src/rows.rs', 'crates/una-social/src/rows.rs', 'modules/discussions/src/rows.rs', 'modules/events/src/rows.rs']) {
    const text = readFileSync(root(file), 'utf8');
    const consts = Object.fromEntries([...text.matchAll(/pub const (\w+): &str = "([^"]+)";/g)].map((m) => [m[1], m[2]]));
    // The declarations, not a test of one further down the file.
    for (const m of text.split('#[cfg(test)]')[0].matchAll(/RowActionSpec \{\s*name: (\w+),[\s\S]*?states: &\[([^\]]*)\]/g)) {
        declared.push({ name: consts[m[1]], states: [...m[2].matchAll(/"([^"]+)"/g)].map((s) => s[1]), file });
    }
}
test('the server declares the actions this client performs', () => {
    assert.deepEqual(declared.map((d) => d.name).sort(), [
        'discussions.lock',
        'discussions.mark_read',
        'discussions.pin',
        'discussions.resolve',
        'discussions.subscribe',
        'events.rsvp',
        'graph.follow',
        'graph.friend',
        'groups.join',
        'identity.dismiss',
        'social.delete',
        'social.edit',
        'social.favorite',
        'social.feature',
        'social.report',
    ]);
});
test('every state an action is declared with is one this client performs', () => {
    for (const d of declared) for (const s of d.states) assert.ok(r.step(d.name, s, '1') || r.LOCAL.includes(d.name), `${d.name}/${s}`);
});
test('one who may not connect or join is offered only the way back', () => {
    const nothing = { connect: false, join: false };
    const left = (name) => declared.find((d) => d.name === name).states.filter((s) => r.offered(name, s, nothing));
    assert.deepEqual(left('graph.follow'), ['following']);
    assert.deepEqual(left('graph.friend').sort(), ['friends', 'requested']);
    assert.deepEqual(left('groups.join'), ['requested']);
    assert.deepEqual(left('events.rsvp'), ['attending']);
    for (const d of declared) for (const s of d.states) assert.ok(r.offered(d.name, s, { connect: true, join: true }), `${d.name}/${s}`);
});
test('every action and state is worded in English and Russian, with a name for the row', () => {
    const catalogs = ['crates/una-graph/i18n', 'crates/una-identity/i18n', 'modules/groups/i18n', 'crates/una-social/i18n', 'modules/discussions/i18n', 'modules/events/i18n'].flatMap((dir) => ['en', 'ru'].map((l) => [`${dir}/${l}.json`, JSON.parse(readFileSync(root(`${dir}/${l}.json`), 'utf8'))]));
    const has = (lang, key) => catalogs.some(([file, c]) => file.endsWith(`${lang}.json`) && typeof c[key] === 'string');
    for (const d of declared) {
        for (const lang of ['en', 'ru']) {
            for (const key of [`row_action.${d.name}`, `row_action.${d.name}.help`, ...d.states.flatMap((s) => [`row_action.${d.name}.${s}`, `row_action.${d.name}.${s}.named`])]) {
                assert.ok(has(lang, key), `${lang}: ${key}`);
            }
        }
    }
    // A name for the row holds the words shown, as WCAG's label in name has it.
    for (const [file, c] of catalogs) {
        for (const [key, words] of Object.entries(c)) {
            if (!key.startsWith('row_action.') || !key.endsWith('.named')) continue;
            const shown = c[key.slice(0, -'.named'.length)];
            assert.ok(words.toLowerCase().includes(shown.toLowerCase()), `${file}: “${words}” holds “${shown}”`);
        }
    }
});

// ---------- The sources ----------
const sources = readdirSync(fileURLToPath(new URL('../src/rows/', import.meta.url)))
    .filter((f) => /\.tsx?$/.test(f))
    .map((f) => [f, readFileSync(fileURLToPath(new URL(`../src/rows/${f}`, import.meta.url)), 'utf8')]);
test('every write goes through app/send.ts', () => {
    for (const [file, text] of sources) assert.ok(!/\bfetch\(/.test(text), `${file} calls fetch`);
    assert.ok(sources.some(([, text]) => text.includes("from '../app/send'")));
});
test('nothing of the guests’ blocks is imported, so their chunk stays whole', () => {
    for (const [file, text] of sources) assert.ok(!/from '\.\.\/blocks\//.test(text), `${file} imports blocks/`);
});
test('no markup is set from what una-rs sends', () => {
    for (const [file, text] of sources) assert.ok(!/innerHTML/.test(text), `${file} sets innerHTML`);
});

console.log(`${passed} passed${process.exitCode ? ', some failed' : ''}`);
