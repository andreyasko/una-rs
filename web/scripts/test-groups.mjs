// Groups for a member (docs/web-member-groups.md): which address is which
// section, what the header offers by the API's answer, what each member's
// row offers by the viewer's role (the server's rules, modules/groups/src/
// members.rs), the content lists' routes and rows, and what a form sends.
// Also reads the groups' sources for the review's rules: no markup from the
// API, no timers that ask, every write through app/send.ts.
//
//   node scripts/test-groups.mjs

import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { answers } from '../src/app/gate.ts';
import {
    addPage,
    changes,
    confirmsName,
    CONTENT_KINDS,
    contentPath,
    contentRow,
    groupMay,
    joined,
    left,
    linkUrl,
    memberActions,
    memberTabs,
    outranks,
    sections,
    standing,
    withoutRow,
} from '../src/groups/model.ts';
import { groupSectionAt, screenAt, sectionPath } from '../src/groups/routes.ts';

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

const viewer = (status, role, more = {}) => ({ status, role, can_post: false, can_edit: false, can_moderate: false, can_invite: false, can_delete: false, ...more });
const group = (more = {}) => ({
    id: '7',
    handle: null,
    display_name: 'Readers',
    about: '',
    visibility: 'public',
    join_policy: 'open',
    post_policy: 'members',
    member_count: 3,
    created_at: '2026-11-01T10:00:00Z',
    featured: false,
    viewer: null,
    ...more,
});
const member = (id, role, status = 'active') => ({ profile: { id }, role, status, since: '2026-11-01T10:00:00Z' });

// ---------- Addresses ----------
test("a group's sections are sections of its page; its invite link and a new group are the app's own screens", () => {
    assert.deepEqual(groupSectionAt('/groups/7/about'), { id: '7', page: '/groups/7', section: 'about' });
    assert.deepEqual(groupSectionAt('/groups/7/members/'), { id: '7', page: '/groups/7', section: 'members' });
    assert.deepEqual(groupSectionAt('/groups/7/content'), { id: '7', page: '/groups/7', section: 'content' });
    assert.deepEqual(groupSectionAt('/groups/7/edit'), { id: '7', page: '/groups/7', section: 'settings' });
    for (const path of ['/groups/7/about', '/groups/7/members', '/groups/7/content', '/groups/7/edit']) assert.equal(screenAt(path), null, path);
    assert.deepEqual(screenAt('/groups/7/join'), { kind: 'join', id: '7' });
    assert.deepEqual(screenAt('/groups/new'), { kind: 'new' });
});
test("the timeline and the list are the layout's pages, and anything else is no screen and no section", () => {
    for (const path of ['/groups', '/groups/7', '/groups/7/', '/groups/7/files', '/groups/7/members/x', '/groups/abc/about', '/groups//about', '/profiles/7/about', '/', '/groups/new/x']) {
        assert.equal(screenAt(path), null, path);
        assert.equal(groupSectionAt(path), null, path);
    }
    assert.equal(groupSectionAt('/groups/7/join'), null);
});
test('each section has its address, and the address is that section again', () => {
    for (const s of ['timeline', 'about', 'members', 'content', 'settings']) {
        const path = sectionPath('7', s);
        assert.equal(s === 'timeline' ? path : groupSectionAt(path)?.section, s === 'timeline' ? '/groups/7' : s);
    }
});
test("every address the app answers for groups is in the gate's default list", () => {
    const lib = readFileSync(fileURLToPath(new URL('../../crates/una-web/src/lib.rs', import.meta.url)), 'utf8');
    const routes = [...lib.slice(lib.indexOf('pub const MEMBER_ROUTES')).split('];')[0].matchAll(/"([^"]+)"/g)].map((m) => m[1]);
    for (const path of ['/groups', '/groups/new', '/groups/7', '/groups/7/about', '/groups/7/members', '/groups/7/content', '/groups/7/edit', '/groups/7/join']) {
        assert.ok(answers(routes, path), path);
    }
});

// ---------- The header ----------
test('an outsider joins an open group, asks to join one that needs approval, and is offered nothing at an invite-only one', () => {
    assert.equal(groupMay(group()).join, 'join');
    assert.equal(groupMay(group({ join_policy: 'approval' })).join, 'ask');
    assert.equal(groupMay(group({ join_policy: 'invite' })).join, null);
    assert.deepEqual(standing(group({ join_policy: 'invite' })), { kind: 'outside', join: null });
    assert.equal(groupMay(group()).leave, null);
    assert.equal(groupMay(group()).chat, false);
});
test('a request can be cancelled, an invitation accepted or declined, and a ban offers nothing', () => {
    const asked = groupMay(group({ join_policy: 'approval', viewer: viewer('pending', 'member') }));
    assert.deepEqual([asked.join, asked.leave], [null, 'cancel']);
    const invited = groupMay(group({ join_policy: 'invite', viewer: viewer('invited', 'member') }));
    assert.deepEqual([invited.join, invited.leave], ['accept', 'decline']);
    const banned = groupMay(group({ viewer: viewer('banned', 'member') }));
    assert.deepEqual([banned.join, banned.leave, banned.invite, banned.chat], [null, null, false, false]);
});
test("a member leaves and chats; the owner leaves only by giving the group away; the tools are the API's word", () => {
    const m = groupMay(group({ viewer: viewer('active', 'member', { can_invite: true }) }));
    assert.deepEqual([m.join, m.leave, m.chat, m.invite, m.moderate, m.edit, m.remove], [null, 'leave', true, true, false, false, false]);
    const o = groupMay(group({ viewer: viewer('active', 'owner', { can_edit: true, can_moderate: true, can_invite: true, can_delete: true }) }));
    assert.deepEqual([o.leave, o.invite, o.moderate, o.edit, o.remove], [null, true, true, true, true]);
});
test('Settings is a section for those who may edit the group', () => {
    assert.deepEqual(sections(group()), ['timeline', 'about', 'members', 'content']);
    assert.deepEqual(sections(group({ viewer: viewer('active', 'admin', { can_edit: true }) })).at(-1), 'settings');
});
test('a join counts the member once and gives a member what members may; leaving takes it away', () => {
    const now = joined(group(), 'active');
    assert.equal(now.member_count, 4);
    assert.deepEqual([now.viewer.status, now.viewer.role, now.viewer.can_post, now.viewer.can_invite, now.viewer.can_edit], ['active', 'member', true, true, false]);
    assert.equal(joined(group({ post_policy: 'admins', join_policy: 'approval' }), 'active').viewer.can_post, false);
    const asked = joined(group({ join_policy: 'approval' }), 'pending');
    assert.deepEqual([asked.member_count, asked.viewer.status, asked.viewer.can_post], [3, 'pending', false]);
    assert.equal(joined(now, 'active'), now, 'joined twice, nothing changes');
    assert.deepEqual([left(now).member_count, left(now).viewer], [3, null]);
    assert.equal(left(asked).member_count, 3, 'a withdrawn request was never counted');
});

// ---------- Members ----------
test('roles: the owner outranks everyone, nobody outranks their own role', () => {
    assert.ok(outranks('owner', 'admin') && outranks('admin', 'moderator') && outranks('moderator', 'member'));
    assert.ok(!outranks('admin', 'admin') && !outranks('member', 'moderator') && !outranks('admin', 'owner'));
});
test('a member acts on nobody, and nobody acts on themselves', () => {
    assert.deepEqual(memberActions('member', 's', member('x', 'member')), []);
    assert.deepEqual(memberActions(null, 's', member('x', 'member')), []);
    assert.deepEqual(memberActions('owner', 'x', member('x', 'owner')), []);
});
test("requests, invitations and bans are moderators' to answer", () => {
    for (const role of ['owner', 'admin', 'moderator']) {
        assert.deepEqual(memberActions(role, 's', member('x', 'member', 'pending')), ['approve', 'decline'], role);
        assert.deepEqual(memberActions(role, 's', member('x', 'member', 'invited')), ['withdraw'], role);
        assert.deepEqual(memberActions(role, 's', member('x', 'member', 'banned')), ['unban'], role);
    }
});
test('a moderator removes and bans members, and changes no role', () => {
    assert.deepEqual(memberActions('moderator', 's', member('x', 'member')), ['remove', 'ban']);
    assert.deepEqual(memberActions('moderator', 's', member('x', 'moderator')), []);
});
test('an admin sets moderators and members, never names an admin, and acts on no admin', () => {
    assert.deepEqual(memberActions('admin', 's', member('x', 'member')), ['make_moderator', 'remove', 'ban']);
    assert.deepEqual(memberActions('admin', 's', member('x', 'moderator')), ['make_member', 'remove', 'ban']);
    assert.deepEqual(memberActions('admin', 's', member('x', 'admin')), []);
    assert.deepEqual(memberActions('admin', 's', member('x', 'owner')), []);
});
test('the owner names admins and gives the group to an active member', () => {
    assert.deepEqual(memberActions('owner', 's', member('x', 'member')), ['make_admin', 'make_moderator', 'make_owner', 'remove', 'ban']);
    assert.deepEqual(memberActions('owner', 's', member('x', 'admin')), ['make_moderator', 'make_member', 'make_owner', 'remove', 'ban']);
    assert.ok(!memberActions('owner', 's', member('x', 'member', 'pending')).includes('make_owner'));
});
test('everyone sees who is in; moderators also who asked, was invited and is banned', () => {
    assert.deepEqual(memberTabs(false), ['active']);
    assert.deepEqual(memberTabs(true), ['active', 'pending', 'invited', 'banned']);
});
test('a page of members adds only who isn\'t shown yet, and a row leaves by its id', () => {
    const key = (m) => m.profile.id;
    const one = addPage({ items: [], next: null }, { items: [member('a', 'owner'), member('b', 'member')], next_cursor: 'c1' }, key);
    const two = addPage(one, { items: [member('b', 'member'), member('c', 'member')], next_cursor: null }, key);
    assert.deepEqual([two.items.map(key), two.next], [['a', 'b', 'c'], null]);
    assert.deepEqual(withoutRow(two, key, 'b').items.map(key), ['a', 'c']);
});

// ---------- Content ----------
test("each kind is its own list, in the group's context", () => {
    assert.deepEqual([...CONTENT_KINDS], ['posts', 'discussions', 'events', 'photos', 'videos', 'files', 'albums']);
    assert.equal(contentPath('posts', '7', null), '/posts?context=7&limit=20');
    assert.equal(contentPath('events', '7', 'abc'), '/events?context=7&limit=20&cursor=abc');
});
test("a row is the item's title (else its summary), who posted it, when, and a link to its page", () => {
    const p = contentRow('posts', { id: 1, title: ' An article ', author: { id: '2', display_name: 'Ana' }, published_at: '2026-11-02T00:00:00Z', created_at: '2026-11-01T00:00:00Z' });
    assert.deepEqual([p.id, p.kind, p.title, p.author.display_name, p.at, p.href], ['1', 'post', 'An article', 'Ana', '2026-11-02T00:00:00Z', '/posts/1']);
    assert.equal(contentRow('photos', { id: '3', kind: 'photo', title: '', excerpt: 'A view', author: null, created_at: 'x' }).title, 'A view');
    assert.equal(contentRow('files', { id: '4', kind: 'video', title: 'Clip' }).href, '/videos/4', 'a file item is shown by its own kind');
    assert.equal(contentRow('events', { id: '5', title: 'Meetup', starts_at: '2027-01-01T18:00:00Z', created_at: 'y' }).at, '2027-01-01T18:00:00Z');
    assert.equal(contentRow('discussions', { id: '6', title: '' }).title, '');
});

// ---------- Forms ----------
const details = (more = {}) => ({ display_name: 'Readers', handle: '', about: '', visibility: 'public', join_policy: 'open', post_policy: 'members', ...more });
test('a new group sends every field, a handle only when there is one, without its @', () => {
    assert.deepEqual(changes(null, details({ display_name: '  Readers ', about: ' hi ' })), { display_name: 'Readers', about: 'hi', visibility: 'public', join_policy: 'open', post_policy: 'members' });
    assert.equal(changes(null, details({ handle: '@readers' })).handle, 'readers');
});
test("an edit sends only what changed, so it never writes over another admin's change", () => {
    assert.deepEqual(changes(group(), details()), {});
    assert.deepEqual(changes(group(), details({ join_policy: 'approval', about: 'New' })), { about: 'New', join_policy: 'approval' });
    assert.deepEqual(changes(group({ handle: 'readers' }), details({ handle: 'readers' })), {});
    assert.deepEqual(changes(group({ handle: 'readers' }), details({ handle: 'books' })), { handle: 'books' });
});
test("deleting waits for the group's name, letter case and spaces at the ends aside", () => {
    assert.ok(confirmsName(' readers ', 'Readers'));
    assert.ok(!confirmsName('Reader', 'Readers'));
    assert.ok(!confirmsName('', ''));
});
test("an invite link is the address una-rs made, else this site's own", () => {
    assert.equal(linkUrl({ url: 'https://site.example/groups/7/join?token=t', token: 't' }, 'https://other', '7'), 'https://site.example/groups/7/join?token=t');
    assert.equal(linkUrl({ url: 'javascript:alert(1)', token: 'a b' }, 'https://site.example', '7'), 'https://site.example/groups/7/join?token=a%20b');
});

// ---------- The sources ----------
const dir = fileURLToPath(new URL('../src/groups/', import.meta.url));
const sources = readdirSync(dir)
    .filter((f) => /\.tsx?$/.test(f))
    .map((f) => [f, readFileSync(dir + f, 'utf8')]);
test('no markup from the API: nothing in the groups is set as HTML', () => {
    for (const [f, src] of sources) assert.ok(!/innerHTML|outerHTML|insertAdjacentHTML/.test(src), f);
});
test('nothing is asked for on a timer', () => {
    for (const [f, src] of sources) assert.ok(!/setInterval/.test(src), f);
});
test('every write goes through app/send.ts, from api.ts alone', () => {
    for (const [f, src] of sources) {
        assert.ok(!/\bfetch\(/.test(src), `${f} calls fetch`);
        if (f !== 'api.ts') assert.ok(!/from '\.\.\/app\/send'/.test(src), `${f} writes by itself`);
    }
});

console.log(`${passed} groups tests passed`);
