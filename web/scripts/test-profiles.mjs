// A profile's page for a member (docs/web-member-profiles.md), in Node (type
// stripping): what a press on the header changes before una-rs answers,
// where each press is sent, which section an address shows, and the edit
// form's body, which carries only what changed. Also reads src/profiles/'s
// sources for the rules the slice keeps: every write through app/send.ts,
// no markup set from the API, no timer that asks, and nothing of the guests'
// blocks imported but through the registry (one of them imported alone
// splits them off the takeover's chunk, which has 1 KB of room).
//
//   node scripts/test-profiles.mjs

import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { registerHooks } from 'node:module';
import { fileURLToPath } from 'node:url';

// The sources import each other without an extension, as the build does.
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

const { unfinished, unreadable } = await import('../src/forms/unfinished.ts').catch(() => ({}));
const p = { ...(await import('../src/profiles/logic.ts')), ...(await import('../src/profiles/address.ts')) };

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

const none = { following: false, followed_by: false, friends: false, request_sent: false, request_received: false, blocking: false, muting: false };
const counts = { followers: 3, following: 2, friends: 1 };

// ---------- Where the two stand ----------
test('the friend standing reads the relation: friends first, then a request either way', () => {
    assert.equal(p.friendship(none), 'none');
    assert.equal(p.friendship({ ...none, request_sent: true }), 'sent');
    assert.equal(p.friendship({ ...none, request_received: true }), 'received');
    assert.equal(p.friendship({ ...none, friends: true, request_sent: true }), 'friends');
    assert.deepEqual(p.friendActions('none'), ['befriend']);
    assert.deepEqual(p.friendActions('sent'), ['cancel']);
    assert.deepEqual(p.friendActions('received'), ['accept', 'decline']);
    assert.deepEqual(p.friendActions('friends'), ['unfriend']);
});

// ---------- What a press shows before the answer ----------
test('following counts the viewer among the followers once; unfollowing takes them off', () => {
    const f = p.after(none, counts, 'follow');
    assert.equal(f.relation.following, true);
    assert.equal(f.counts.followers, 4);
    assert.equal(p.after(f.relation, f.counts, 'follow').counts.followers, 4, 'a second follow counts nothing');
    const u = p.after(f.relation, f.counts, 'unfollow');
    assert.equal(u.relation.following, false);
    assert.equal(u.counts.followers, 3);
    assert.equal(p.after(none, { ...counts, followers: 0 }, 'unfollow').counts.followers, 0, 'never below nothing');
});
test('asking to be friends is a request sent; asked first, it is accepting', () => {
    assert.equal(p.after(none, counts, 'befriend').relation.request_sent, true);
    assert.equal(p.after(none, counts, 'befriend').counts.friends, 1);
    const both = p.after({ ...none, request_received: true }, counts, 'befriend');
    assert.equal(both.relation.friends, true);
    assert.equal(both.relation.request_received, false);
});
test('accepting makes friends, who follow each other', () => {
    const a = p.after({ ...none, request_received: true }, counts, 'accept');
    assert.deepEqual(a.relation, { ...none, friends: true, following: true, followed_by: true });
    assert.deepEqual(a.counts, { followers: 4, following: 3, friends: 2 });
});
test('ending a friendship or a request leaves the follows as they were', () => {
    const friends = { ...none, friends: true, following: true, followed_by: true };
    const u = p.after(friends, counts, 'unfriend');
    assert.equal(u.relation.friends, false);
    assert.equal(u.relation.following, true);
    assert.equal(u.relation.followed_by, true);
    assert.equal(u.counts.friends, 0);
    assert.equal(p.after({ ...none, request_sent: true }, counts, 'cancel').relation.request_sent, false);
    assert.equal(p.after({ ...none, request_received: true }, counts, 'decline').relation.request_received, false);
    assert.equal(p.after({ ...none, request_sent: true }, counts, 'cancel').counts.friends, 1, 'a request was never a friend');
});
test('a block ends following both ways and the friendship, as una-rs does', () => {
    const b = p.after({ ...none, friends: true, following: true, followed_by: true }, counts, 'block');
    assert.deepEqual(b.relation, { ...none, blocking: true });
    assert.deepEqual(b.counts, { followers: 2, following: 1, friends: 0 });
    assert.equal(p.after(b.relation, b.counts, 'unblock').relation.blocking, false);
    assert.equal(p.after(b.relation, b.counts, 'unblock').relation.following, false, 'what a block ended stays ended');
});
test('muting is a mark of its own', () => {
    assert.equal(p.after(none, counts, 'mute').relation.muting, true);
    assert.equal(p.after({ ...none, muting: true }, counts, 'unmute').relation.muting, false);
    assert.deepEqual(p.after(none, counts, 'mute').counts, counts);
});
test('what was shown is never changed in place', () => {
    const r = { ...none };
    const c = { ...counts };
    p.after(r, c, 'block');
    p.after(r, c, 'accept');
    assert.deepEqual(r, none);
    assert.deepEqual(c, counts);
});
test('each press goes to its route; block and unfriend ask first', () => {
    assert.deepEqual(p.route('follow'), { method: 'POST', path: 'follow' });
    assert.deepEqual(p.route('unfollow'), { method: 'DELETE', path: 'follow' });
    for (const a of ['befriend', 'accept']) assert.deepEqual(p.route(a), { method: 'POST', path: 'friend' });
    for (const a of ['unfriend', 'cancel', 'decline']) assert.deepEqual(p.route(a), { method: 'DELETE', path: 'friend' });
    assert.deepEqual(p.route('mute'), { method: 'POST', path: 'mute' });
    assert.deepEqual(p.route('unblock'), { method: 'DELETE', path: 'block' });
    assert.deepEqual(['follow', 'unfollow', 'befriend', 'accept', 'unfriend', 'cancel', 'decline', 'mute', 'unmute', 'block', 'unblock'].filter(p.asksFirst), ['unfriend', 'block']);
});

// ---------- Sections ----------
test('the path names a section of a profile’s page, and the query a kind of content', () => {
    assert.equal(p.sectionAt('/people/7', ''), null);
    assert.equal(p.sectionAt('/people/7/timeline', ''), null);
    assert.equal(p.sectionAt('/people/7/nonsense', ''), null);
    assert.equal(p.sectionAt('/people/7/about/x', ''), null);
    assert.equal(p.sectionAt('/people/ana/about', ''), null);
    assert.equal(p.sectionAt('/posts/7/about', ''), null);
    assert.equal(p.sectionAt('/profiles/7/about', ''), null, 'the old address is the server’s to redirect');
    assert.equal(p.sectionAt('/groups/7/about', ''), null, 'a group’s sections are the groups’ own');
    assert.deepEqual(p.sectionAt('/people/7/about', ''), { page: '/people/7', section: 'about', kind: 'posts' });
    assert.deepEqual(p.sectionAt('/people/7/about/', ''), { page: '/people/7', section: 'about', kind: 'posts' });
    assert.deepEqual(p.sectionAt('/organizations/7/content', '?kind=photos'), { page: '/organizations/7', section: 'content', kind: 'photos' });
    assert.deepEqual(p.sectionAt('/people/7/content', '?kind=../../admin'), { page: '/people/7', section: 'content', kind: 'posts' });
    assert.deepEqual(p.sectionAt('/people/7/friends', '?section=about'), { page: '/people/7', section: 'friends', kind: 'posts' });
});
test('the layout’s page of an address: a section’s is its profile’s', () => {
    assert.equal(p.pageOf('/people/7/followers'), '/people/7');
    assert.equal(p.pageOf('/organizations/7/about'), '/organizations/7');
    for (const path of ['/people/7', '/people', '/groups/7/about', '/posts/7', '/']) assert.equal(p.pageOf(path), path);
});
test('a section’s address and its list, and back', () => {
    assert.equal(p.sectionHref('/people/7', null), '/people/7');
    assert.equal(p.sectionHref('/people/7', 'followers'), '/people/7/followers');
    assert.equal(p.sectionHref('/people/7', 'content'), '/people/7/content');
    assert.equal(p.sectionHref('/people/7', 'content', 'posts'), '/people/7/content');
    assert.equal(p.sectionHref('/organizations/7', 'content', 'videos'), '/organizations/7/content?kind=videos');
    for (const s of p.SECTIONS) {
        for (const k of p.CONTENT_KINDS) {
            const url = new URL(p.sectionHref('/people/7', s, k), 'http://x');
            assert.deepEqual(p.sectionAt(url.pathname, url.search), { page: '/people/7', section: s, kind: s === 'content' ? k : 'posts' });
        }
    }
    assert.equal(p.sectionPath('7', 'followers', 'posts', null), '/profiles/7/followers?limit=20');
    assert.equal(p.sectionPath('7', 'friends', 'posts', 'a b'), '/profiles/7/friends?limit=20&cursor=a%20b');
    assert.equal(p.sectionPath('7', 'content', 'events', null), '/events?author=7&limit=20');
    assert.equal(p.sectionPath('7', 'about', 'posts', null), null);
    assert.equal(p.messageHref('7'), '/messages/new?to=7');
    assert.equal(p.shareUrl('https://site.example', { id: '7', kind: 'person' }), 'https://site.example/people/7');
    assert.equal(p.shareUrl('https://site.example', { id: '7', kind: 'organization' }), 'https://site.example/organizations/7');
});

// ---------- The edit form's body ----------
const hints = [
    { field: 'display_name', widget: 'text' },
    { field: 'handle', widget: 'text' },
    { field: 'about', widget: 'textarea' },
    { field: 'visible_to', widget: 'select' },
    { field: 'contactable_by', widget: 'select' },
    { field: 'fields.gender', widget: 'select', entry: { list: 'fields', name: 'gender', value_type: 'select' } },
    { field: 'fields.birthday', widget: 'date', entry: { list: 'fields', name: 'birthday', value_type: 'date' } },
    { field: 'fields.height', widget: 'number', entry: { list: 'fields', name: 'height', value_type: 'number' } },
    { field: 'fields.likes', widget: 'checkboxes', entry: { list: 'fields', name: 'likes', value_type: 'checkboxes' }, audience: { default: 'public', choices: ['public', 'friends'] } },
    { field: 'fields.age', widget: 'range', entry: { list: 'fields', name: 'age', value_type: 'range' } },
    { field: 'fields.single', widget: 'toggle', entry: { list: 'fields', name: 'single', value_type: 'boolean' } },
    { field: 'fields.bio', widget: 'rich_text', entry: { list: 'fields', name: 'bio', value_type: 'rich_text' } },
];
const values = {
    display_name: 'Mira',
    handle: 'mira',
    about: 'Hello',
    visible_to: 'public',
    contactable_by: 'public',
    'fields.gender': '2',
    'fields.birthday': '1990-04-05',
    'fields.height': 170,
    'fields.likes': ['a', 'b'],
    'fields.age': { min: 20, max: 30 },
    'fields.single': true,
    'fields.bio': '<p>One &amp; two</p><p>Three</p>',
};
/** A form holding `values` as the editor draws them, with `changes` over them. */
function formOf(changes = {}) {
    const held = {
        display_name: 'Mira',
        handle: 'mira',
        about: 'Hello',
        visible_to: 'public',
        contactable_by: 'public',
        'fields.gender': '2',
        'fields.birthday': '1990-04-05',
        'fields.height': '170',
        'fields.likes': ['a', 'b'],
        'fields.age.min': '20',
        'fields.age.max': '30',
        'fields.single': 'on',
        'fields.bio': values['fields.bio'],
        'fields.likes.audience': 'public',
        ...changes,
    };
    return {
        get: (n) => (Array.isArray(held[n]) ? (held[n][0] ?? null) : (held[n] ?? null)),
        getAll: (n) => (Array.isArray(held[n]) ? held[n] : held[n] === undefined || held[n] === null ? [] : [held[n]]),
    };
}
test('a form left as it came sends nothing', () => {
    assert.deepEqual(p.editBody(hints, values, formOf()), {});
});
test('the profile’s own properties are sent as themselves, only those changed', () => {
    assert.deepEqual(p.editBody(hints, values, formOf({ display_name: ' Mira M. ', visible_to: 'friends' })), { display_name: 'Mira M.', visible_to: 'friends' });
    assert.deepEqual(p.editBody(hints, values, formOf({ handle: '' })), { handle: null }, 'an emptied handle is taken off');
    assert.deepEqual(p.editBody(hints, values, formOf({ about: 'Hello  ' })), {}, 'spaces at the ends change nothing');
});
test('the site’s fields are entries of their list, tagged with their type; one emptied is null', () => {
    assert.deepEqual(p.editBody(hints, values, formOf({ 'fields.gender': '1', 'fields.height': '' })), {
        fields: [
            { field: 'gender', value: { type: 'select', value: '1' } },
            { field: 'height', value: null },
        ],
    });
    assert.deepEqual(p.editBody(hints, values, formOf({ 'fields.likes': ['b'] })).fields, [{ field: 'likes', value: { type: 'checkboxes', values: ['b'] } }]);
    assert.deepEqual(p.editBody(hints, values, formOf({ 'fields.age.max': '40' })).fields, [{ field: 'age', value: { type: 'range', min: 20, max: 40 } }]);
    assert.deepEqual(p.editBody(hints, values, formOf({ 'fields.single': null })).fields, [{ field: 'single', value: { type: 'boolean', value: false } }]);
    assert.deepEqual(p.editBody(hints, { ...values, 'fields.single': null }, formOf({ 'fields.single': null })), {}, 'a box never ticked stays unset');
    assert.deepEqual(p.editBody(hints, values, formOf({ 'fields.single': null })).fields, [{ field: 'single', value: { type: 'boolean', value: false } }], 'and one unticked says no');
    assert.deepEqual(p.editBody(hints, { ...values, 'fields.height': null }, formOf({ 'fields.height': '1.5e2' })).fields, [{ field: 'height', value: { type: 'number', value: 150 } }]);
    assert.deepEqual(p.editBody(hints, values, formOf({ 'fields.height': 'tall' })).fields, [{ field: 'height', value: null }], 'not a number: nothing kept, so cleared');
});
test('rich text goes out as the editor wrote it: links, marks and lists stay', () => {
    const written = '<p>One <strong>two</strong> <a href="https://example.com/">three</a></p><ul><li>four</li></ul>';
    assert.deepEqual(p.editBody(hints, { ...values, 'fields.bio': '<p>One</p>' }, formOf({ 'fields.bio': written })).fields, [{ field: 'bio', value: { type: 'rich_text', value_html: written } }]);
    assert.deepEqual(p.editBody(hints, { ...values, 'fields.bio': written }, formOf({ 'fields.bio': written })), {}, 'left as it was, nothing is sent');
    assert.deepEqual(p.editBody(hints, values, formOf({ 'fields.bio': '' })).fields, [{ field: 'bio', value: null }], 'emptied, it is taken off');
});

// ---------- What can't be read ----------
/** A form of controls as the DOM lists them: what `unfinished` reads of each. */
const control = (name, validity = {}, more = {}) => ({ name, validity, willValidate: true, closest: () => null, ...more });
const picker = (name, validity) => control('', validity, { closest: (of) => (of === '.ui-date-picker' ? { querySelector: () => ({ name }) } : null) });
const rootOf = (...elements) => ({ elements });
test('a control whose input can’t be read is named: a number, a date and time, a date control by the name it is sent under', () => {
    assert.deepEqual(unfinished(rootOf(control('fields.height', { badInput: true }), control('fields.city'), control('fields.at', { badInput: true }))), ['fields.height', 'fields.at']);
    assert.deepEqual(unfinished(rootOf(picker('fields.birthday', { customError: true }), picker('fields.other', {}))), ['fields.birthday']);
});
test('an empty required one is not among them, nor one that is off or has no name', () => {
    assert.deepEqual(unfinished(rootOf(control('display_name', { valueMissing: true }), picker('fields.birthday', { valueMissing: true }), control('fields.height', { badInput: true }, { willValidate: false }), control('', { badInput: true }))), []);
});
test('what holds a form back: a field that can’t be read, and a range with one end', () => {
    const held = (root, changes) => unreadable(root, formOf(changes), hints).map((u) => [u.hint.field, u.code]);
    assert.deepEqual(held(rootOf(), {}), []);
    assert.deepEqual(held(rootOf(control('fields.height', { badInput: true })), { 'fields.height': '' }), [['fields.height', 'invalid']]);
    assert.deepEqual(held(rootOf(), { 'fields.age.max': ' ' }), [['fields.age', 'half_range']]);
    assert.deepEqual(held(rootOf(), { 'fields.age.min': '', 'fields.age.max': '' }), [], 'both emptied, it is taken off');
    assert.deepEqual(held(rootOf(control('fields.age.min', { badInput: true })), { 'fields.age.min': '', 'fields.age.max': '' }), [['fields.age', 'invalid']], 'an end that can’t be read isn’t an emptied one');
});
test('an audience chosen for a value is sent with its field, alone when the value stays', () => {
    assert.deepEqual(p.editBody(hints, values, formOf({ 'fields.likes.audience': 'friends' })).fields, [{ field: 'likes', audience: 'friends' }]);
    assert.deepEqual(p.editBody(hints, { ...values, 'fields.likes.audience': 'friends' }, formOf({ 'fields.likes.audience': 'friends' })), {});
});
test('a select’s choices are its schema’s enum, through $defs', () => {
    const schema = { properties: { visible_to: { oneOf: [{ $ref: '#/$defs/FieldAudience' }, { type: 'null' }] }, plain: { enum: ['x'] } }, $defs: { FieldAudience: { enum: ['public', 'members', 'private'] } } };
    assert.deepEqual(p.ownChoices(schema, 'visible_to'), ['public', 'members', 'private']);
    assert.deepEqual(p.ownChoices(schema, 'plain'), ['x']);
    assert.deepEqual(p.ownChoices(schema, 'missing'), []);
    assert.equal(p.errorField(hints[5]), 'fields.gender');
    assert.equal(p.errorField(hints[0]), 'display_name');
});

// ---------- The sources ----------
const dir = fileURLToPath(new URL('../src/profiles/', import.meta.url));
const sources = readdirSync(dir)
    .filter((f) => /\.tsx?$/.test(f))
    .map((f) => [f, readFileSync(dir + f, 'utf8')]);
test('every write goes through app/send.ts, from api.ts alone', () => {
    for (const [file, text] of sources) {
        assert.ok(!/\bfetch\(|XMLHttpRequest/.test(text), `${file} makes a request of its own`);
        if (file !== 'api.ts') assert.ok(!/from '\.\.\/app\/send'/.test(text), `${file} writes without api.ts`);
    }
});
test('no markup is set from the API, and nothing asks on a timer', () => {
    for (const [file, text] of sources) {
        assert.ok(!/innerHTML|insertAdjacentHTML|outerHTML|document\.write|\beval\(|new Function/.test(text), `${file} writes markup`);
        assert.ok(!/setInterval/.test(text), `${file} has an interval`);
    }
});
test('the guests’ blocks come through the registry only, so their chunk stays whole; what every block shares, and what a page is headed by, is in parts and subject', () => {
    for (const [file, text] of sources) for (const m of text.matchAll(/from '\.\.\/blocks\/([^']+)'/g)) assert.ok(['registry', 'parts', 'subject'].includes(m[1]), `${file} imports blocks/${m[1]}`);
});

if (process.exitCode) console.error('test-profiles: failed');
else console.log(`test-profiles: ${passed} tests passed`);
