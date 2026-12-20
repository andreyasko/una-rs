// A member's layout forms (src/forms/model.ts, docs/web-member-forms.md): the
// fields a form shows from what `GET /forms/{name}` answers (fixtures in
// scripts/fixtures/forms, as una-rs serves them), what each starts at, the
// body a submit sends, where a refusal's errors go and where the made item
// lives. Also reads form.tsx for the review's rules: every write through
// app/send.ts, no markup from the API.
//
//   node scripts/test-forms.mjs

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { acceptOf, actionPath, applies, audiencesFor, bodyOf, bodyValue, clearable, describe, madePath, resolveProp, startValues, targetOf, toLocalInput } from '../src/forms/model.ts';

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

const fixture = (name) => JSON.parse(readFileSync(new URL(`./fixtures/forms/${name}.json`, import.meta.url), 'utf8'));
const post = fixture('posts.new');
const event = fixture('events.new');
const photos = fixture('photos.new');
const video = fixture('videos.new');
const group = fixture('groups.new');
const by = (fields, name) => fields.find((f) => f.name === name);

test("a form's fields are its hints in order, with what the schema says of each", () => {
    const fields = describe(post);
    assert.deepEqual(
        fields.map((f) => [f.name, f.widget]),
        [
            ['title', 'text'],
            ['summary', 'textarea'],
            ['body_html', 'rich_text'],
            ['cover_media_id', 'media'],
            ['media_ids', 'media'],
            ['category_id', 'select'],
            ['context_id', 'context'],
            ['audience', 'select'],
            ['status', 'select'],
            ['publish_at', 'date_time'],
            ['anonymous', 'toggle'],
            ['comments_enabled', 'toggle'],
            ['poll', 'poll'],
        ],
    );
    assert.equal(by(fields, 'title').required, true);
    assert.equal(by(fields, 'body_html').required, true);
    assert.equal(by(fields, 'summary').nullable, true);
    assert.equal(by(fields, 'media_ids').many, true);
    assert.equal(by(fields, 'cover_media_id').many, false);
    // The audience and status are `$ref`s to enums; the status's default sits beside its `$ref`.
    assert.deepEqual(by(fields, 'audience').prop.enum, ['public', 'members', 'followers', 'friends', 'context', 'private', 'selected']);
    assert.equal(by(fields, 'audience').nullable, true);
    assert.equal(by(fields, 'status').prop.default, 'published');
    // The audience's roles and friends aren't fields of their own: they go with the audience.
    assert.ok(!by(fields, 'selected_roles') && !by(fields, 'selected_profiles'));
});

test('a choice may be left empty only when nothing else would be chosen: never one with a default', () => {
    const groupFields = describe(group);
    for (const name of ['visibility', 'join_policy', 'post_policy']) assert.equal(clearable(by(groupFields, name)), false, name);
    const postFields = describe(post);
    assert.equal(clearable(by(postFields, 'status')), false);
    assert.equal(clearable(by(postFields, 'audience')), true);
    assert.equal(clearable(by(postFields, 'category_id')), true);
});
test('a property follows `$ref`s and folds `null` in, whichever way the schema says it', () => {
    const schema = { $defs: { Id: { type: 'string' }, S: { type: 'string', enum: ['a', 'b'] } } };
    assert.deepEqual(resolveProp(schema, { oneOf: [{ $ref: '#/$defs/Id' }, { type: 'null' }] }), { prop: { type: 'string' }, nullable: true });
    assert.deepEqual(resolveProp(schema, { type: ['integer', 'null'] }), { prop: { type: 'integer' }, nullable: true });
    assert.deepEqual(resolveProp(schema, { $ref: '#/$defs/S', default: 'b' }), { prop: { type: 'string', enum: ['a', 'b'], default: 'b' }, nullable: false });
});

test('a schema property with no hint is shown by its type, and one no widget fits is left out', () => {
    const fields = describe({ schema: { properties: { a: { type: 'boolean' }, b: { type: 'array', items: { type: 'string' } }, c: { type: 'string', format: 'date-time' } } }, fields: [] });
    assert.deepEqual(
        fields.map((f) => [f.name, f.widget]),
        [
            ['a', 'toggle'],
            ['c', 'date_time'],
        ],
    );
});

test('an event starts in the viewer\'s time zone, its toggles at their defaults', () => {
    const fields = describe(event);
    const start = startValues(fields, event);
    assert.equal(start.timezone, Intl.DateTimeFormat().resolvedOptions().timeZone);
    assert.equal(start.all_day, false);
    assert.equal(start.comments_enabled, true);
    assert.equal(start.status, 'published');
    assert.deepEqual(start.media_ids, []);
    assert.equal(start.cover_media_id, '');
});

test('a group from the address is where a new item starts', () => {
    const fields = describe(post);
    assert.equal(startValues(fields, post, { context_id: '42' }).context_id, '42');
});

test("a new post sends what was set and una-rs's defaults stand for the rest", () => {
    const fields = describe(post);
    const start = startValues(fields, post);
    const body = bodyOf(fields, { ...start, title: 'A walk', body_html: '<p>Up the hill.</p>' }, start, false);
    assert.deepEqual(body, { title: 'A walk', body_html: '<p>Up the hill.</p>' });
});

test('a required field left empty is sent empty, so una-rs says what it lacks', () => {
    const fields = describe(post);
    const start = startValues(fields, post);
    assert.deepEqual(bodyOf(fields, start, start, false), { title: '', body_html: '' });
});

test('uploads, a group, a toggle turned off and a poll go as una-rs takes them', () => {
    const fields = describe(post);
    const start = startValues(fields, post);
    const body = bodyOf(
        fields,
        { ...start, title: 'T', body_html: 'B', media_ids: ['5', '6'], cover_media_id: '7', context_id: '9', comments_enabled: false, poll: { question: ' Which? ', options: ['a ', '', ' b'], hidden_results: true } },
        start,
        false,
    );
    assert.deepEqual(body, { title: 'T', body_html: 'B', media_ids: ['5', '6'], cover_media_id: '7', context_id: '9', comments_enabled: false, poll: { question: 'Which?', options: ['a', 'b'], hidden_results: true } });
});

test("a post's time to publish shows, and goes, only while it is scheduled", () => {
    const fields = describe(post);
    const at = by(fields, 'publish_at');
    const start = startValues(fields, post);
    assert.equal(applies(at, start), false);
    assert.equal(applies(at, { ...start, status: 'scheduled' }), true);
    const local = '2027-03-01T09:30';
    const later = bodyOf(fields, { ...start, title: 'T', body_html: 'B', status: 'scheduled', publish_at: local }, start, false);
    assert.equal(later.status, 'scheduled');
    assert.equal(later.publish_at, new Date(local).toISOString());
    const now = bodyOf(fields, { ...start, title: 'T', body_html: 'B', publish_at: local }, start, false);
    assert.ok(!('publish_at' in now));
});

test('an event sends its times as ISO, its capacity as a number, and its zone', () => {
    const fields = describe(event);
    const start = { ...startValues(fields, event), timezone: '' };
    const body = bodyOf(fields, { ...start, title: 'Meetup', starts_at: '2027-01-05T18:00', capacity: '40', timezone: 'Europe/Berlin' }, start, false);
    assert.deepEqual(body, { title: 'Meetup', starts_at: new Date('2027-01-05T18:00').toISOString(), timezone: 'Europe/Berlin', capacity: 40 });
    assert.equal(bodyValue(by(fields, 'capacity'), ''), null);
});

test('the audience `selected` takes its roles with it; another leaves them', () => {
    const fields = describe(post);
    const start = startValues(fields, post);
    assert.deepEqual(bodyOf(fields, { ...start, title: 'T', body_html: 'B', audience: 'selected', selected_roles: ['member'] }, start, false), { title: 'T', body_html: 'B', audience: 'selected', selected_roles: ['member'] });
    assert.deepEqual(bodyOf(fields, { ...start, title: 'T', body_html: 'B', audience: 'friends', selected_roles: ['member'] }, start, false), { title: 'T', body_html: 'B', audience: 'friends' });
});

test("a group's members are an audience only with a group chosen", () => {
    const audience = by(describe(post), 'audience');
    assert.ok(!audiencesFor(audience, false).includes('context'));
    assert.ok(audiencesFor(audience, true).includes('context'));
});

test('an edit sends only what changed', () => {
    const form = { ...post, method: 'PATCH', values: { title: 'Old', body_html: '<p>x</p>', comments_enabled: true, status: 'published' } };
    const fields = describe(form);
    const start = startValues(fields, form);
    assert.deepEqual(bodyOf(fields, { ...start, title: 'New' }, start, true), { title: 'New' });
    assert.deepEqual(bodyOf(fields, start, start, true), {});
});

test("a refusal's errors land on the shown field they belong to", () => {
    const shown = ['title', 'body_html', 'media_ids', 'poll', 'audience'];
    assert.equal(targetOf('title', shown), 'title');
    assert.equal(targetOf('poll.options', shown), 'poll');
    assert.equal(targetOf('media_ids[2]', shown), 'media_ids');
    assert.equal(targetOf('selected_roles', shown), 'audience');
    assert.equal(targetOf('publish_at', shown), null);
    assert.equal(targetOf('titles', shown), null);
});

test('the made item is opened at its page: the first of several uploads, a video, an event', () => {
    assert.equal(madePath('posts.new', { id: '12' }), '/posts/12');
    assert.equal(madePath('events.new', { id: '3' }), '/events/3');
    assert.equal(madePath('photos.new', [{ id: '8' }, { id: '9' }]), '/photos/8');
    assert.equal(madePath('videos.new', { id: '4', kind: 'video' }), '/videos/4');
    assert.equal(madePath('files.new', []), null);
    assert.equal(madePath('identity.login', { id: '1' }), null);
});

test('the action is called under the API, and uploads take what the hint accepts', () => {
    assert.equal(actionPath('/api/v1/posts'), '/posts');
    assert.equal(acceptOf(by(describe(photos), 'media_ids')), 'image/*');
    assert.equal(acceptOf(by(describe(video), 'media_id')), 'video/*');
    assert.equal(acceptOf({ hint: { accept: 'any' }, many: true }), undefined);
    assert.equal(acceptOf(by(describe(post), 'cover_media_id')), 'image/*');
    assert.equal(acceptOf(by(describe(post), 'media_ids')), 'image/*,video/*');
});

test('an edited time shows in local time, as a datetime-local holds it', () => {
    const d = new Date(2027, 0, 5, 18, 7);
    assert.equal(toLocalInput(d.toISOString()), '2027-01-05T18:07');
    assert.equal(toLocalInput(null), '');
    assert.equal(toLocalInput('nonsense'), '');
});

test('form.tsx writes through app/send.ts and sets no markup', () => {
    const src = readFileSync(new URL('../src/forms/form.tsx', import.meta.url), 'utf8');
    assert.ok(/from '\.\.\/app\/send'/.test(src));
    assert.ok(!/\bfetch\(/.test(src), 'no fetch of its own');
    assert.ok(!/innerHTML/.test(src), 'no markup');
});

console.log(`${passed} forms tests passed`);
