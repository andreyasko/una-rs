// A member's layout forms (src/forms/model.ts, docs/web-member-forms.md): the
// fields a form shows from what `GET /forms/{name}` answers (fixtures in
// scripts/fixtures/forms, as una-rs serves them), what each starts at, the
// body a submit sends, where a refusal's errors go and where the made item
// lives. Also reads form.tsx for the review's rules: every write through
// app/send.ts, no markup from the API.
//
//   node scripts/test-forms.mjs

import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { acceptOf, actionPath, applies, audienceIn, audiencesAt, bodyOf, bodyValue, clearable, describe, enumOf, fromZonedInput, leavePath, localZone, madePath, problemsOf, resolveProp, startValues, statusesFor, targetOf, toZonedInput, zoneOf } from '../src/forms/model.ts';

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
test("an item's audience or status has no empty choice, which would leave it as it is; a category may be taken off", () => {
    const fields = describe({ ...post, values: {} });
    assert.equal(clearable(by(fields, 'audience'), true), false);
    assert.equal(clearable(by(fields, 'status'), true), false);
    assert.equal(clearable(by(fields, 'category_id'), true), true);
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
    const start = startValues(fields, post, { context_id: '42' });
    assert.equal(start.context_id, '42');
    // It is sent, though the member never touched it: shown as the group, and left out, the item was made outside it.
    const body = bodyOf(fields, { ...start, title: 'T', body_html: 'B', audience: 'public' }, start, false);
    assert.deepEqual(body, { title: 'T', body_html: 'B', context_id: '42', audience: 'public' });
});

test("the member's own default audience is sent as it is shown", () => {
    const fields = describe(post);
    const start = { ...startValues(fields, post), audience: 'friends' };
    assert.equal(bodyOf(fields, { ...start, title: 'T', body_html: 'B' }, start, false).audience, 'friends');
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
    assert.equal(at.required, true);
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
    assert.deepEqual(body, { title: 'Meetup', starts_at: '2027-01-05T17:00:00.000Z', timezone: 'Europe/Berlin', capacity: 40 });
    assert.equal(bodyValue(by(fields, 'capacity'), '', 'UTC'), null);
});

test('the audience `selected` takes its roles with it; another leaves them', () => {
    const fields = describe(post);
    const start = startValues(fields, post);
    assert.deepEqual(bodyOf(fields, { ...start, title: 'T', body_html: 'B', audience: 'selected', selected_roles: ['member'] }, start, false), { title: 'T', body_html: 'B', audience: 'selected', selected_roles: ['member'] });
    assert.deepEqual(bodyOf(fields, { ...start, title: 'T', body_html: 'B', audience: 'friends', selected_roles: ['member'] }, start, false), { title: 'T', body_html: 'B', audience: 'friends' });
});

test('an item shown to roles keeps them, and the friends picked elsewhere, until its roles change', () => {
    const form = { ...post, method: 'PATCH', values: { title: 'Old', audience: 'selected', selected_roles: ['premium'] } };
    const fields = describe(form);
    const start = startValues(fields, form);
    assert.deepEqual(start.selected_roles, ['premium']);
    assert.deepEqual(bodyOf(fields, { ...start, title: 'New' }, start, true), { title: 'New' });
    assert.deepEqual(bodyOf(fields, { ...start, selected_roles: ['premium', 'vip'] }, start, true), { selected_roles: ['premium', 'vip'] });
    assert.deepEqual(bodyOf(fields, { ...start, audience: 'public' }, start, true), { audience: 'public' });
});

test('the audiences offered are those una-rs keeps where the item goes', () => {
    const all = enumOf(by(describe(post), 'audience'));
    assert.deepEqual(audiencesAt(all, 'none'), ['public', 'members', 'followers', 'friends', 'private', 'selected']);
    assert.deepEqual(audiencesAt(all, 'public'), ['public', 'members', 'context', 'selected']);
    assert.deepEqual(audiencesAt(all, 'members'), ['context', 'selected']);
    // The one an item has is always there to be shown.
    assert.ok(audiencesAt(all, 'members', 'friends').includes('friends'));
    assert.equal(audienceIn('public'), 'public');
    assert.equal(audienceIn('members'), 'context');
    // The server's rule, read from its source: what it keeps in a public group, and in any.
    const rust = readFileSync(new URL('../../modules/groups/src/lib.rs', import.meta.url), 'utf8');
    const rule = rust.slice(rust.indexOf('fn effective_audience')).split('\n}\n')[0];
    assert.match(rule, /\(Seen::Public, Audience::Public \| Audience::Members\) => requested/);
    assert.match(rule, /\(_, Audience::Selected\) => requested/);
    assert.match(rule, /_ => Audience::Context/);
});

test('a status that would be refused is not offered', () => {
    const all = ['draft', 'scheduled', 'published', 'hidden'];
    assert.deepEqual(statusesFor(all, undefined, false), ['draft', 'scheduled', 'published']);
    assert.deepEqual(statusesFor(all, 'draft', true), all);
    assert.deepEqual(statusesFor(all, 'published', true), ['published', 'hidden']);
    assert.deepEqual(statusesFor(all, 'hidden', true), ['published', 'hidden']);
});

test('an edit sends only what changed', () => {
    const form = { ...post, method: 'PATCH', values: { title: 'Old', body_html: '<p>x</p>', comments_enabled: true, status: 'published' } };
    const fields = describe(form);
    const start = startValues(fields, form);
    assert.deepEqual(bodyOf(fields, { ...start, title: 'New' }, start, true), { title: 'New' });
    assert.deepEqual(bodyOf(fields, start, start, true), {});
});

test('text taken out of an item is sent as empty text, which una-rs reads as taken out; `null` it would not', () => {
    const form = { ...post, method: 'PATCH', values: { title: 'Old', summary: 'Short', body_html: '<p>x</p>', cover_media_id: '7', category_id: '3' } };
    const fields = describe(form);
    const start = startValues(fields, form);
    assert.deepEqual(bodyOf(fields, { ...start, title: '', summary: ' ', body_html: '' }, start, true), { title: '', summary: '', body_html: '' });
    // What a `null` does clear.
    assert.deepEqual(bodyOf(fields, { ...start, cover_media_id: '', category_id: '' }, start, true), { cover_media_id: null, category_id: null });
});

test("an item's files are sent whole when one is added or taken away, and not at all otherwise", () => {
    const form = { ...post, method: 'PATCH', values: { title: 'Old', media_ids: ['5', '6'], cover_media_id: '7' } };
    const fields = describe(form);
    const start = startValues(fields, form);
    assert.deepEqual(start.media_ids, ['5', '6']);
    assert.deepEqual(bodyOf(fields, start, start, true), {});
    assert.deepEqual(bodyOf(fields, { ...start, media_ids: ['5', '6', '9'] }, start, true), { media_ids: ['5', '6', '9'] });
    assert.deepEqual(bodyOf(fields, { ...start, media_ids: ['6'] }, start, true), { media_ids: ['6'] });
});

test("an event's times are its own zone's, read and written", () => {
    const form = { ...event, method: 'PATCH', values: { title: 'E', starts_at: '2027-03-05T23:00:00Z', ends_at: null, timezone: 'America/New_York' } };
    const fields = describe(form);
    const start = startValues(fields, form);
    assert.equal(start.starts_at, '2027-03-05T18:00');
    assert.equal(start.ends_at, '');
    assert.deepEqual(bodyOf(fields, { ...start, starts_at: '2027-03-05T19:00' }, start, true), { starts_at: '2027-03-06T00:00:00.000Z' });
    // The same clock time in another zone is another moment.
    assert.deepEqual(bodyOf(fields, { ...start, timezone: 'Asia/Tokyo' }, start, true), { timezone: 'Asia/Tokyo', starts_at: '2027-03-05T09:00:00.000Z' });
    assert.equal(zoneOf({ timezone: 'Nowhere/Land' }), localZone());
});

test('clock times around a change of the clocks', () => {
    assert.equal(fromZonedInput('2027-07-01T12:00', 'Europe/Berlin'), '2027-07-01T10:00:00.000Z');
    assert.equal(fromZonedInput('2027-01-01T12:00', 'Asia/Kolkata'), '2027-01-01T06:30:00.000Z');
    // Berlin skips 02:00 to 03:00 on 28 March 2027 and has it twice on 31 October: past the change, and the first.
    assert.equal(fromZonedInput('2027-03-28T02:30', 'Europe/Berlin'), '2027-03-28T01:30:00.000Z');
    assert.equal(fromZonedInput('2027-10-31T02:30', 'Europe/Berlin'), '2027-10-31T00:30:00.000Z');
    assert.equal(fromZonedInput('2027-03-28T01:59', 'Europe/Berlin'), '2027-03-28T00:59:00.000Z');
    assert.equal(fromZonedInput('2027-03-28T03:00', 'Europe/Berlin'), '2027-03-28T01:00:00.000Z');
    // New York: skipped on 14 March, twice on 7 November.
    assert.equal(fromZonedInput('2027-03-14T02:30', 'America/New_York'), '2027-03-14T07:30:00.000Z');
    assert.equal(fromZonedInput('2027-11-07T01:30', 'America/New_York'), '2027-11-07T05:30:00.000Z');
    assert.equal(fromZonedInput('', 'UTC'), null);
    assert.equal(fromZonedInput('tomorrow', 'UTC'), null);
    for (const zone of ['UTC', 'Pacific/Auckland', 'America/St_Johns', 'Pacific/Kiritimati']) {
        for (let ms = Date.UTC(2027, 0, 1); ms < Date.UTC(2028, 0, 1); ms += 37 * 3_600_000) {
            const iso = new Date(ms).toISOString();
            assert.equal(fromZonedInput(toZonedInput(iso, zone), zone), iso, `${zone} ${iso}`);
        }
    }
});

test('what una-rs could not name the field of is said before anything is sent', () => {
    const fields = describe(event);
    const start = startValues(fields, event);
    const codes = (values, unread = []) => problemsOf(fields, { ...start, ...values }, unread).map((e) => [e.field, e.code]);
    const whole = { title: 'E', starts_at: '2027-01-05T18:00' };
    assert.deepEqual(codes(whole), []);
    assert.deepEqual(codes({}), [['title', 'required'], ['starts_at', 'required']]);
    assert.deepEqual(codes({ ...whole, capacity: '1.5' }), [['capacity', 'not_integer']]);
    assert.deepEqual(codes({ ...whole, capacity: '99999999999' }), [['capacity', 'out_of_range']]);
    assert.deepEqual(codes({ ...whole, capacity: '40' }), []);
    assert.deepEqual(codes(whole, ['ends_at']), [['ends_at', 'unfinished']]);
    assert.deepEqual(codes({ ...whole, timezone: 'Nowhere/Land' }), [['timezone', 'invalid_timezone']]);
    // One the browser doesn't know stays with an item from before, until it or a time told in it changes.
    const kept = { ...start, ...whole, timezone: 'Foo/Bar' };
    const edited = (values) => problemsOf(fields, { ...kept, ...values }, [], kept).map((e) => [e.field, e.code]);
    assert.deepEqual(edited({ title: 'Other' }), []);
    assert.deepEqual(edited({ starts_at: '2027-01-06T18:00' }), [['timezone', 'invalid_timezone']]);
    assert.deepEqual(edited({ timezone: 'Foo/Baz' }), [['timezone', 'invalid_timezone']]);
    // As the edit form opens such an event, and sends it.
    const stored = startValues(fields, { ...event, method: 'PATCH', values: { title: 'E', starts_at: '2027-01-05T18:00:00Z', timezone: 'Foo/Bar' } });
    const renamed = { ...stored, title: 'Other' };
    assert.equal(stored.timezone, 'Foo/Bar');
    assert.deepEqual(problemsOf(fields, renamed, [], stored), []);
    assert.deepEqual(bodyOf(fields, renamed, stored, true), { title: 'Other' });
    // An empty title alone is una-rs's to refuse, in its own words.
    assert.deepEqual(codes({ ...whole, title: '' }), []);
    const posts = describe(post);
    assert.deepEqual(problemsOf(posts, { ...startValues(posts, post), title: 'T', body_html: 'B', status: 'scheduled' }, []).map((e) => [e.field, e.code]), [['publish_at', 'required']]);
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

test("Cancel with nothing of the app behind the form leads to what it is about", () => {
    assert.equal(leavePath({ name: 'posts.edit', action: '/api/v1/posts/12' }, true), '/posts/12');
    assert.equal(leavePath({ name: 'events.new', action: '/api/v1/events' }, false), '/events');
    assert.equal(leavePath({ name: 'identity.profile', action: '/api/v1/profiles/1' }, true), '/');
});

test('an edited time shows as a datetime-local holds it; one that is no time shows nothing', () => {
    const d = new Date(2027, 0, 5, 18, 7);
    assert.equal(toZonedInput(d.toISOString(), localZone()), '2027-01-05T18:07');
    assert.equal(toZonedInput(null, 'UTC'), '');
    assert.equal(toZonedInput('nonsense', 'UTC'), '');
});

test("every refusal a member's form can meet has words, in the module's catalog, una-rs's or the app's", () => {
    const root = fileURLToPath(new URL('../..', import.meta.url));
    const files = readdirSync(root + 'modules', { recursive: true, encoding: 'utf8' }).map((f) => `modules/${f}`).concat(readdirSync(root + 'crates', { recursive: true, encoding: 'utf8' }).map((f) => `crates/${f}`));
    const words = new Set(files.filter((f) => /^[^/]+\/[^/]+\/i18n\/en\.json$/.test(f)).flatMap((f) => Object.keys(JSON.parse(readFileSync(root + f, 'utf8')))));
    // The members' forms send none of these: a field the form doesn't have, an audience the site fixed, a category's own page.
    const never = new Set(['unknown_field', 'not_in_form', 'audience_fixed', 'invalid_slug', 'invalid_cursor', 'unknown_answer', 'not_selected', 'invalid_state', 'invalid_category', 'invalid_parent']);
    const sources = files.filter((f) => /^modules\/(posts|discussions|events|files|albums|groups)\/src\/.*\.rs$/.test(f) || ['kind', 'polls'].some((n) => f === `crates/una-social/src/${n}.rs`) || f === 'crates/una-media/src/profile_images.rs' || f === 'crates/una-fields/src/values.rs');
    const codes = new Set();
    for (const f of sources) {
        const code = readFileSync(root + f, 'utf8').split('#[cfg(test)]')[0];
        for (const m of code.matchAll(/,\s*"([a-z_0-9]{3,40})",\s*(?:format!\(\s*)?"[A-Z]/g)) codes.add(m[1]);
        for (const m of code.matchAll(/problem\(\s*"([a-z_0-9]+)"/g)) codes.add(m[1]);
    }
    assert.ok(codes.size > 20, 'the codes are read from the source');
    const bare = [...codes].filter((c) => !never.has(c) && !words.has(`problem.${c}`) && !words.has(`web.problem.${c}`));
    assert.deepEqual(bare, []);
});

test('form.tsx writes through app/send.ts and sets no markup', () => {
    const src = readFileSync(new URL('../src/forms/form.tsx', import.meta.url), 'utf8');
    assert.ok(/from '\.\.\/app\/send'/.test(src));
    assert.ok(!/\bfetch\(/.test(src), 'no fetch of its own');
    assert.ok(!/innerHTML/.test(src), 'no markup');
});

console.log(`${passed} forms tests passed`);
