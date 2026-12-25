import test from 'node:test';
import assert from 'node:assert/strict';
import * as model from './form-model.ts';
import { problemTarget } from './fields.ts';

process.env.TZ = 'Australia/Sydney';

const AUDIENCES = ['public', 'members', 'followers', 'friends', 'context', 'private', 'selected'];
const maybe = (ref: string) => ({ oneOf: [{ $ref: `#/$defs/${ref}` }, { type: 'null' }] });
const text = { type: 'string' };
const maybeText = { type: ['string', 'null'] };
const time = { type: 'string', format: 'date-time' };
const maybeTime = { type: ['string', 'null'], format: 'date-time' };
const hint = (field: string, widget: string, more: object = {}) => ({ field, widget, options: null, accept: null, link: null, label_key: null, audience: null, entry: null, when: null, ...more });
const $defs = {
    Id: text,
    Audience: { type: 'string', enum: AUDIENCES },
    Visibility: { type: 'string', enum: ['public', 'closed', 'secret'] },
};

/** `events.new` and `events.edit` as `/forms/{name}` answers them, as far as forms read them. */
const FIELDS = [
    hint('title', 'text'), hint('summary', 'textarea'), hint('body_html', 'rich_text'), hint('cover_media_id', 'media'), hint('media_ids', 'media'),
    hint('starts_at', 'date_time'), hint('ends_at', 'date_time'), hint('timezone', 'text'), hint('location', 'text'), hint('capacity', 'number'),
];
const NEW = {
    name: 'events.new',
    method: 'POST',
    values: null,
    fields: [...FIELDS, hint('context_id', 'context', { options: '/me/groups' }), hint('audience', 'select')],
    schema: {
        $defs,
        required: ['title', 'starts_at', 'timezone'],
        properties: {
            title: text, summary: maybeText, body_html: text, starts_at: time, ends_at: maybeTime, timezone: text, location: maybeText,
            capacity: { type: ['integer', 'null'], format: 'int32' }, context_id: maybe('Id'), audience: maybe('Audience'),
            selected_profiles: { type: 'array', items: text }, selected_roles: { type: 'array', items: text },
            cover_media_id: maybe('Id'), media_ids: { type: 'array', items: text },
        },
    },
};
const EDIT = {
    name: 'events.edit',
    method: 'PATCH',
    fields: [...FIELDS, hint('audience', 'select')],
    schema: {
        $defs,
        properties: {
            title: maybeText, summary: maybeText, body_html: maybeText, starts_at: maybeTime, ends_at: maybeTime, timezone: maybeText, location: maybeText,
            capacity: { type: ['integer', 'null'], format: 'int32' }, audience: maybe('Audience'),
            selected_profiles: { type: ['array', 'null'], items: text }, selected_roles: { type: ['array', 'null'], items: text },
            cover_media_id: maybe('Id'), media_ids: { type: ['array', 'null'], items: text },
        },
    },
    values: {
        title: 'Meetup', summary: 'Short', body_html: '<p>Long</p>', starts_at: '2027-03-05T23:00:00Z', ends_at: null, timezone: 'America/New_York',
        location: 'Hall', capacity: 20, audience: 'selected', selected_roles: ['premium'], cover_media_id: '7', media_ids: ['8', '9'],
    } as Record<string, unknown>,
};

/** A form opened, changed and submitted: the body it sends. */
function sent(form: any, change: Record<string, unknown> = {}, preset: Record<string, unknown> = {}) {
    const { fields, initial, data } = opened(form, change, preset);
    return model.bodyOf({ fields, data, initial, editing: form.method === 'PATCH' });
}
function opened(form: any, change: Record<string, unknown> = {}, preset: Record<string, unknown> = {}) {
    const fields = model.describe(form);
    const initial = model.startValues(fields, form.values, preset);
    return { fields, initial, data: { ...initial, ...change } };
}
const wrong = (form: any, change: Record<string, unknown> = {}) => {
    const { fields, initial, data } = opened(form, change);
    return Object.fromEntries(model.checkForm({ fields, data, initial, editing: form.method === 'PATCH' }).map((w) => [w.key, w.code]));
};
const field = (form: any, name: string) => model.describe(form).find((f) => f.name === name)!;
/** What a new event needs, so a test can say only what it is about. */
const ENOUGH = { title: 'Meetup', starts_at: '2027-03-05 18:00:00Z', timezone: 'America/New_York' };

test('a group the query names is sent with a new item, though nobody touched it', () => {
    assert.equal(sent(NEW, ENOUGH, { context_id: '5' }).context_id, '5');
    assert.ok(!('context_id' in sent(NEW, ENOUGH)));
});

test('a new item starts with no audience and sends none, so the form shows no default it keeps to itself', () => {
    assert.equal(opened(NEW).initial.audience, '');
    assert.ok(!('audience' in sent(NEW, ENOUGH, { context_id: '5' })));
});

test('an edit sends nothing that was left as it was', () => {
    assert.deepEqual(sent(EDIT), {});
    assert.deepEqual(sent(EDIT, { title: 'Party' }), { title: 'Party' });
});

test('an emptied text is sent as empty on an edit, as null means "not sent" to una-rs', () => {
    assert.deepEqual(sent(EDIT, { title: '', summary: '', body_html: '', location: '' }), { title: '', summary: '', body_html: '', location: '' });
    // The rest is cleared with null, and a new item's empty text is left out.
    assert.deepEqual(sent(EDIT, { capacity: '', cover_media_id: '' }), { capacity: null, cover_media_id: null });
    assert.ok(!('summary' in sent(NEW, { ...ENOUGH, summary: '' })));
});

test("an emptied handle is null: una-rs takes the handle away with it, and refuses ''", () => {
    const form = { method: 'PATCH', fields: [hint('handle', 'text')], schema: { properties: { handle: maybeText } }, values: { handle: 'crew' } };
    assert.deepEqual(sent(form, { handle: '' }), { handle: null });
});

test('a select over an enum has no empty choice on an edit, where una-rs would keep the old one', () => {
    assert.ok(model.mayBeEmpty(field(NEW, 'audience'), false));
    assert.ok(!model.mayBeEmpty(field(EDIT, 'audience'), true));
    // A category can be taken off.
    const category = { fields: [hint('category_id', 'select', { options: '/posts/categories' })], schema: { $defs, properties: { category_id: maybe('Id') } } };
    assert.ok(model.mayBeEmpty(field(category, 'category_id'), true));
});

test('attachments and the cover: an edit starts from the present ones', () => {
    const { initial } = opened(EDIT);
    assert.deepEqual(initial.media_ids, ['8', '9']);
    assert.equal(initial.cover_media_id, '7');
    assert.deepEqual(sent(EDIT, { media_ids: ['8', '9', '10'] }), { media_ids: ['8', '9', '10'] });
    assert.deepEqual(sent(EDIT, { cover_media_id: '11' }), { cover_media_id: '11' });
});

test("an event's times are in the zone typed in the form", () => {
    assert.equal(opened(EDIT).initial.starts_at, '2027-03-05 18:00');
    // As NEO's picker writes 18:00 (its Z isn't UTC).
    assert.equal(sent(NEW, ENOUGH).starts_at, '2027-03-05T23:00:00.000Z');
    assert.deepEqual(sent(EDIT, { starts_at: '2027-03-05 19:00:00Z' }), { starts_at: '2027-03-06T00:00:00.000Z' });
    // The same time in another zone is another instant.
    assert.deepEqual(sent(EDIT, { timezone: 'Europe/Berlin' }), { timezone: 'Europe/Berlin', starts_at: '2027-03-05T17:00:00.000Z' });
});

test("a time in a form without a zone is the device's", () => {
    const form = { method: 'PATCH', fields: [hint('publish_at', 'date_time')], schema: { properties: { publish_at: maybeTime } }, values: { publish_at: '2027-03-05T07:00:00Z' } };
    assert.equal(opened(form).initial.publish_at, '2027-03-05 18:00');
    assert.deepEqual(sent(form, { publish_at: '2027-03-05 19:00:00Z' }), { publish_at: '2027-03-05T08:00:00.000Z' });
});

test('a time is not read in a zone nobody typed: an unknown one is said under its field', () => {
    assert.deepEqual(wrong(NEW, { ...ENOUGH, timezone: 'Europe/Be' }), { timezone: 'invalid_timezone' });
    assert.deepEqual(wrong(EDIT, { timezone: 'Europe/Be' }), { timezone: 'invalid_timezone' });
    // One una-rs took before doesn't stand in the way of another change.
    const old = { ...EDIT, values: { ...EDIT.values, timezone: 'Mars/Base' } };
    assert.deepEqual(wrong(old, { title: 'Party' }), {});
    assert.deepEqual(sent(old, { title: 'Party' }), { title: 'Party' });
    assert.deepEqual(wrong(old, { starts_at: '2027-03-05 19:00:00Z' }), { timezone: 'invalid_timezone' });
});

test('a required date left empty is said under its field, before anything is sent', () => {
    assert.deepEqual(wrong(NEW, { title: 'Meetup' }), { starts_at: 'required' });
    assert.deepEqual(wrong(NEW, ENOUGH), {});
    // What a text lacks una-rs says itself.
    assert.deepEqual(wrong(NEW, { ...ENOUGH, title: '' }), {});
});

test('a number una-rs could not read is said under its field', () => {
    for (const capacity of ['1.5', 'ten', '1,5']) assert.deepEqual(wrong(NEW, { ...ENOUGH, capacity }), { capacity: 'whole_number' }, capacity);
    for (const capacity of ['99999999999', '-99999999999']) assert.deepEqual(wrong(NEW, { ...ENOUGH, capacity }), { capacity: 'out_of_range' }, capacity);
    for (const capacity of ['', ' ', '20', ' 20 ']) assert.deepEqual(wrong(NEW, { ...ENOUGH, capacity }), {}, capacity);
    assert.equal(sent(NEW, { ...ENOUGH, capacity: ' 20 ' }).capacity, 20);
    assert.deepEqual(sent(EDIT, { capacity: ' ' }), { capacity: null });
    const bounded = { method: 'POST', fields: [hint('n', 'number')], schema: { properties: { n: { type: 'number', minimum: 1, maximum: 5 } } } };
    assert.deepEqual(wrong(bounded, { n: '2.5' }), {});
    assert.deepEqual(wrong(bounded, { n: '6' }), { n: 'out_of_range' });
    assert.deepEqual(wrong(bounded, { n: 'x' }), { n: 'number' });
});

test('in a group only the audiences it keeps are offered', () => {
    const offered = (group: any, present?: string) => model.audiencesIn(AUDIENCES, group, present);
    assert.deepEqual(offered(null), ['public', 'members', 'followers', 'friends', 'private', 'selected']);
    assert.deepEqual(offered({ visibility: 'public' }), ['public', 'members', 'context', 'selected']);
    assert.deepEqual(offered({ visibility: 'closed' }), ['context', 'selected']);
    assert.deepEqual(offered({ visibility: 'secret' }), ['context', 'selected']);
    // A group not read yet: what any keeps. An item's own audience is always there.
    assert.deepEqual(offered({}), ['context', 'selected']);
    assert.deepEqual(offered({ visibility: 'closed' }, 'public'), ['public', 'context', 'selected']);
    assert.deepEqual(offered(undefined, 'friends'), ['friends']);
});

test('an audience the chosen group would not keep becomes its members', () => {
    const settled = (chosen: string, group: any) => model.settledAudience(chosen, model.audiencesIn(AUDIENCES, group));
    assert.equal(settled('friends', { visibility: 'public' }), 'context');
    assert.equal(settled('public', { visibility: 'closed' }), 'context');
    assert.equal(settled('public', { visibility: 'public' }), 'public');
    assert.equal(settled('selected', { visibility: 'secret' }), 'selected');
    assert.equal(settled('', { visibility: 'secret' }), '');
    // Out of the group again: una-rs's default.
    assert.equal(settled('context', null), '');
});

test('the audience `selected` takes roles, sent only when they changed', () => {
    const { fields, initial } = opened(EDIT);
    const names = fields.filter((f) => model.SHOWN.has(f.widget)).map((f) => f.name);
    assert.equal(names[names.indexOf('audience') + 1], 'selected_roles');
    assert.deepEqual(initial.selected_roles, ['premium']);
    assert.deepEqual(sent(EDIT, { title: 'Party' }), { title: 'Party' });
    assert.deepEqual(sent(EDIT, { selected_roles: ['premium', 'staff'] }), { selected_roles: ['premium', 'staff'] });
    assert.deepEqual(sent(NEW, { ...ENOUGH, audience: 'selected', selected_roles: ['premium'] }).selected_roles, ['premium']);
    // Another audience takes none.
    assert.deepEqual(sent(EDIT, { audience: 'friends', selected_roles: [] }), { audience: 'friends' });
    // What is wrong with the picks is said there.
    const targets = fields.map((f) => ({ key: f.key, name: f.name, applies: true }));
    assert.equal(problemTarget('selected_profiles', targets), 'selected_roles');
    assert.equal(problemTarget('selected_roles', targets), 'selected_roles');
});

/** `posts.new` and `posts.edit`, as far as their schedule goes. */
const STATUSES = ['published', 'draft', 'scheduled', 'hidden'];
const post = (values: Record<string, unknown> | null) => ({
    name: values ? 'posts.edit' : 'posts.new',
    method: values ? 'PATCH' : 'POST',
    values,
    fields: [hint('title', 'text'), hint('status', 'select'), hint('publish_at', 'date_time')],
    schema: {
        $defs: { PostStatus: { type: 'string', enum: STATUSES } },
        required: values ? [] : ['title'],
        properties: {
            title: values ? maybeText : text,
            status: values ? maybe('PostStatus') : { $ref: '#/$defs/PostStatus', default: 'published' },
            publish_at: maybeTime,
        },
    },
});

test('a time to publish at is asked for, sent and needed only while the post is scheduled', () => {
    const at = '2027-03-05 18:00:00Z';
    const fresh = post(null);
    const shown = (status: string) => {
        const { fields, data } = opened(fresh, { status });
        return model.applies(field(fresh, 'publish_at'), fields, data);
    };
    assert.deepEqual([shown('published'), shown('draft'), shown('scheduled')], [false, false, true]);
    assert.equal('publish_at' in sent(fresh, { title: 'P', publish_at: at }), false);
    assert.equal(sent(fresh, { title: 'P', status: 'scheduled', publish_at: at }).publish_at, '2027-03-05T07:00:00.000Z');
    assert.deepEqual(wrong(fresh, { title: 'P', status: 'scheduled' }), { publish_at: 'required' });
    assert.deepEqual(wrong(fresh, { title: 'P' }), {});
    // A draft that becomes scheduled needs one too, though the empty time itself was left alone.
    const draft = post({ title: 'P', status: 'draft', publish_at: null });
    assert.deepEqual(wrong(draft, { status: 'scheduled' }), { publish_at: 'required' });
    assert.deepEqual(wrong(draft, { title: 'Q' }), {});
});

test('only the statuses una-rs would keep are offered', () => {
    assert.deepEqual(model.statusesFor(STATUSES, 'published', false), ['published', 'draft', 'scheduled']);
    assert.deepEqual(model.statusesFor(STATUSES, 'draft', true), STATUSES);
    assert.deepEqual(model.statusesFor(STATUSES, 'published', true), ['published', 'hidden']);
    assert.deepEqual(model.statusesFor(STATUSES, 'hidden', true), ['published', 'hidden']);
});
