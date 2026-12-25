import test from 'node:test';
import assert from 'node:assert/strict';
import { audienceStateKey, entryInput, entryValue, formatDay, problemTarget, rangeBounds, stateKey, valueText } from './fields.ts';

test('each widget sends its value tagged with the field type', () => {
    assert.deepEqual(entryValue('date', 'date', '1990-04-05'), { type: 'date', value: '1990-04-05' });
    assert.deepEqual(entryValue('select', 'select', '2'), { type: 'select', value: '2' });
    assert.deepEqual(entryValue('radio', 'radio', 'red'), { type: 'radio', value: 'red' });
    assert.deepEqual(entryValue('checkboxes', 'checkboxes', ['PT', 'FR']), { type: 'checkboxes', values: ['PT', 'FR'] });
    assert.deepEqual(entryValue('multi_select', 'multi_select', ['a']), { type: 'multi_select', values: ['a'] });
    assert.deepEqual(entryValue('range', 'range', '3-7'), { type: 'range', min: 3, max: 7 });
    assert.deepEqual(entryValue('range', 'range', '-5-2.5'), { type: 'range', min: -5, max: 2.5 });
    assert.deepEqual(entryValue('number', 'number', '4.5'), { type: 'number', value: 4.5 });
    assert.deepEqual(entryValue('toggle', 'boolean', 1), { type: 'boolean', value: true });
    assert.deepEqual(entryValue('rich_text', 'rich_text', '<p>x</p>'), { type: 'rich_text', value_html: '<p>x</p>' });
    assert.deepEqual(entryValue('date_time', 'datetime', '2026-01-02T03:04:05Z'), { type: 'datetime', value: '2026-01-02T03:04:05.000Z' });
});

test("a date and time from the picker is the device's, though the picker ends it with a Z", () => {
    process.env.TZ = 'Australia/Sydney';
    assert.deepEqual(entryValue('date_time', 'datetime', '2027-03-05 18:00:00Z'), { type: 'datetime', value: '2027-03-05T07:00:00.000Z' });
    assert.deepEqual(entryValue('date_time', 'datetime', '2027-03-05 18:00'), { type: 'datetime', value: '2027-03-05T07:00:00.000Z' });
});

test('an empty widget clears the field', () => {
    for (const [widget, value] of [['text', ''], ['select', ''], ['checkboxes', []], ['range', ''], ['number', ''], ['date', null]] as const) {
        assert.equal(entryValue(widget, widget, value), null, widget);
    }
});

test('an edit sends what changed: the value, the audience, or both', () => {
    const base = { name: 'pets', widget: 'checkboxes', valueType: 'checkboxes', editing: true };
    assert.equal(entryInput({ ...base, value: ['cat'], before: ['cat'], audience: 'public', audienceBefore: 'public' }), null);
    assert.deepEqual(entryInput({ ...base, value: ['cat', 'dog'], before: ['cat'] }), {
        field: 'pets',
        value: { type: 'checkboxes', values: ['cat', 'dog'] },
    });
    // The audience alone: the value stays as it is.
    assert.deepEqual(entryInput({ ...base, value: ['cat'], before: ['cat'], audience: 'friends', audienceBefore: 'public' }), {
        field: 'pets',
        audience: 'friends',
    });
    // Cleared.
    assert.deepEqual(entryInput({ ...base, value: [], before: ['cat'] }), { field: 'pets', value: null });
});

test('a new item leaves empty fields out', () => {
    const base = { name: 'motto', widget: 'text', valueType: 'text', before: '', editing: false };
    assert.equal(entryInput({ ...base, value: '' }), null);
    assert.equal(entryInput({ ...base, value: '', audience: 'members', audienceBefore: 'public' }), null);
    assert.deepEqual(entryInput({ ...base, value: 'hi', audience: 'members', audienceBefore: 'public' }), {
        field: 'motto',
        value: { type: 'text', value: 'hi' },
        audience: 'members',
    });
});

test("information is worded by the catalog and the viewer's locale", () => {
    const messages = { 'list.Sex.2': 'Woman', 'list.Country.PT': 'Portugal' };
    const field = (value: any, choice_keys?: string[]) => ({ name: 'x', label_key: 'form.fields.x', value, choice_keys, audience: null });
    const yesNo: [string, string] = ['Yes', 'No'];
    assert.equal(valueText(field({ type: 'select', value: '2' }, ['list.Sex.2']), messages, 'en', yesNo), 'Woman');
    assert.equal(
        valueText(field({ type: 'checkboxes', values: ['PT', 'FR'] }, ['list.Country.PT', 'list.Country.FR']), messages, 'en', yesNo),
        'Portugal, FR',
    );
    assert.equal(valueText(field({ type: 'boolean', value: false }), messages, 'en', yesNo), 'No');
    assert.equal(valueText(field({ type: 'range', min: 2, max: 5 }), messages, 'en', yesNo), '2 – 5');
    assert.equal(valueText(field({ type: 'rich_text', value_html: '<p>x</p>' }), messages, 'en', yesNo), null);
    assert.equal(valueText(field({ type: 'date', value: '1990-04-05' }), messages, 'en-US', yesNo), 'Apr 5, 1990');
});

test('a day stays the same day in every time zone', () => {
    assert.equal(formatDay('2000-01-01', 'en-US'), 'Jan 1, 2000');
    assert.equal(formatDay('not a day', 'en-US'), 'not a day');
});

test('form-state keys never collide, whatever the names hold', () => {
    // Names may hold `__`, and a person's field may be named as an organization's prefix.
    const names = ['fields.a__audience', 'fields.a', 'fields.a__b', 'fields.organization', 'fields.organization.audience', 'display_name'];
    const keys = [...names.map(stateKey), ...names.map(audienceStateKey)];
    assert.equal(new Set(keys).size, keys.length, keys.join(' '));
    for (const key of keys) assert.ok(!/[.[\]]/.test(key), `${key} would be read as a path`);
    assert.equal(stateKey('fields.organization.motto'), 'fields:organization:motto');
});

test("a range's bounds come from its rules, and there are none without them", () => {
    const end = { type: 'integer', minimum: 2, maximum: 9 };
    assert.deepEqual(rangeBounds({ properties: { min: end, max: end } }), [2, 9]);
    assert.equal(rangeBounds({ properties: { min: { type: 'number' }, max: { type: 'number' } } }), null);
    assert.equal(rangeBounds({ properties: { min: { minimum: 1 }, max: { minimum: 1 } } }), null);
    assert.equal(rangeBounds({}), null);
});

test('a new item sends its required fields even unchanged', () => {
    const base = { name: 'agree', widget: 'toggle', valueType: 'boolean', editing: false };
    // A required toggle left off is sent as off; an optional one isn't.
    assert.deepEqual(entryInput({ ...base, value: 0, before: 0, required: true }), { field: 'agree', value: { type: 'boolean', value: false } });
    assert.equal(entryInput({ ...base, value: 0, before: 0 }), null);
    // A required range set at its full span.
    const range = { name: 'budget', widget: 'range', valueType: 'range', editing: false, required: true };
    assert.deepEqual(entryInput({ ...range, value: '0-100', before: '0-100' }), { field: 'budget', value: { type: 'range', min: 0, max: 100 } });
    // Unset, it is left out for una-rs to name.
    assert.equal(entryInput({ ...range, value: '', before: '' }), null);
    // An edit still sends only what changed.
    assert.equal(entryInput({ ...range, editing: true, value: '0-100', before: '0-100' }), null);
});

test('an unset range or radio clears the field on an edit', () => {
    assert.equal(entryValue('range', 'range', ''), null);
    assert.deepEqual(entryInput({ name: 'budget', widget: 'range', valueType: 'range', editing: true, value: '', before: '3-7' }), {
        field: 'budget',
        value: null,
    });
    assert.deepEqual(entryInput({ name: 'color', widget: 'radio', valueType: 'radio', editing: true, value: '', before: 'red' }), {
        field: 'color',
        value: null,
    });
});

test("a problem goes on the field that applies, or is the form's", () => {
    const entry = (name: string) => ({ list: 'fields', name });
    const fields = [
        { key: 'kind', name: 'kind', applies: true },
        { key: 'fields:motto', name: 'fields.motto', entry: entry('motto'), applies: false },
        { key: 'fields:organization:motto', name: 'fields.organization.motto', entry: entry('motto'), applies: true },
        { key: 'fields:gender', name: 'fields.gender', entry: entry('gender'), applies: false },
    ];
    assert.equal(problemTarget('fields.motto', fields), 'fields:organization:motto');
    assert.equal(problemTarget('fields.motto.audience', fields), 'fields:organization:motto');
    // A person's field while an organization is chosen: no field to put it on.
    assert.equal(problemTarget('fields.gender', fields), undefined);
    assert.equal(problemTarget('fields[0].field', fields), undefined);
    assert.equal(problemTarget('fields.mottos', fields), undefined);
    assert.equal(problemTarget('kind', fields), 'kind');
});
