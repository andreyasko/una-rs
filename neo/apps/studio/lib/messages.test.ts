import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import {
    MAX_FILE_BYTES,
    fileIssueText,
    insertAt,
    isCustomName,
    messageIssue,
    missingForms,
    nameIssue,
    normalizeTag,
    ownName,
    placeholders,
    pluralArguments,
    pluralFlawText,
    pluralPreview,
    pluralTemplate,
    readEntries,
    sizeIssue,
    splitRefusals,
    wellFormedTag,
    writtenRightToLeft,
} from './messages.ts';

test('tags are kept in lower case with hyphens', () => {
    assert.equal(normalizeTag(' pt_BR '), 'pt-br');
    assert.equal(normalizeTag('ZH-Hant'), 'zh-hant');
});

test('a tag is a language and up to four short parts', () => {
    for (const tag of ['en', 'fil', 'pt-br', 'zh-hant-tw', 'de-ch-1996', 'aa-b-c-d-e']) assert.ok(wellFormedTag(tag), tag);
    for (const tag of ['', 'e', 'engl', 'EN', 'en_us', 'en-', 'en--us', 'en-abcdefghi', 'e1', 'aa-b-c-d-e-f', 'en us']) assert.ok(!wellFormedTag(tag), tag);
});

test('direction follows the script when the tag names one, else the language', () => {
    for (const tag of ['ar', 'he', 'fa', 'ur', 'ar-eg', 'ku-arab', 'AR']) assert.ok(writtenRightToLeft(tag), tag);
    for (const tag of ['en', 'ru', 'ku', 'ar-latn', 'ur-deva']) assert.ok(!writtenRightToLeft(tag), tag);
});

test('a language is named in itself, with a capital, when the runtime can', () => {
    assert.equal(ownName('fr'), 'Français');
    assert.equal(ownName('ru'), 'Русский');
    assert.equal(ownName('DE'), 'Deutsch');
    assert.equal(ownName('not a tag'), null);
    // A well-formed tag no one speaks is not named in English instead.
    assert.equal(ownName('qqq'), null);
});

test('the name of a key of the site’s own', () => {
    for (const name of ['home.title', 'menu-about', 'A_1']) assert.ok(isCustomName(name), name);
    for (const name of ['', 'two words', 'tête', 'a/b', 'x'.repeat(194)]) assert.ok(!isCustomName(name), name);
});

test('arguments are read as una-rs reads them', () => {
    assert.deepEqual(placeholders('Hello'), []);
    assert.deepEqual(placeholders('Hello, {name}! You have {count} new.'), ['name', 'count']);
    assert.deepEqual(placeholders('{name} and {name}'), ['name', 'name']);
    // `{{` is a brace itself; a lone `}` or `}}` is only itself.
    assert.deepEqual(placeholders('Write {{name} as it is'), []);
    assert.deepEqual(placeholders('{{{name}'), ['name']);
    assert.deepEqual(placeholders('a } b }} c'), []);
    assert.deepEqual(placeholders('{_private1}'), ['_private1']);
});

test('a brace that opens nothing is broken', () => {
    for (const message of ['Hello {name', 'Hello {}', 'Hello { name }', 'Hello {Name}', 'Hello {1st}', 'a {b-c} d', '{' + 'a'.repeat(65) + '}']) {
        assert.equal(placeholders(message), null, message);
    }
});

test('a message may name only the arguments its key takes', () => {
    assert.equal(messageIssue('Hello, {name}!', ['name', 'count']), null);
    assert.equal(messageIssue('Just text, with {{braces}}', []), null);
    assert.deepEqual(messageIssue('Hello, {nmae} and {who} and {nmae}', ['name']), { kind: 'unknown', names: ['nmae', 'who'] });
    assert.deepEqual(messageIssue('A title with {name}', []), { kind: 'unknown', names: ['name'] });
    assert.deepEqual(messageIssue('Hello {name', ['name']), { kind: 'broken' });
});

test('a plural’s arguments are the one it follows and those in its forms', () => {
    const message = '{actor} has {count, plural, one {# file for {who}} other {# files in {place}}} {{x}';
    assert.deepEqual(placeholders(message), ['actor', 'count', 'who', 'place']);
    assert.equal(messageIssue(message, ['actor', 'count', 'who', 'place']), null);
    assert.deepEqual(messageIssue(message, ['actor', 'count']), { kind: 'unknown', names: ['who', 'place'] });
    assert.deepEqual(messageIssue('{total, plural, other {#}}', ['count']), { kind: 'unknown', names: ['total'] });
    // A key of the site's own takes no arguments, so no plural.
    assert.deepEqual(messageIssue('{count, plural, other {#}}', []), { kind: 'unknown', names: ['count'] });
});

// The cases una-rs's own tests read (`crates/una-kernel/src/i18n/message.rs`): the same refusals for the same text.
const cases: { refused: { message: string; flaw: string; token?: string }[]; accepted: { message: string; arguments: string[] }[] } = createRequire(import.meta.url)(
    '../../../packages/una-rs-client/test/message-cases.json',
);

test('a message is refused for what una-rs refuses it for', () => {
    assert.ok(cases.refused.length > 40);
    for (const { message, flaw, token } of cases.refused) {
        const expected = flaw === 'broken' ? { kind: 'broken' } : { kind: 'plural', flaw: token === undefined ? { kind: flaw } : { kind: flaw, token } };
        assert.deepEqual(messageIssue(message, ['n', 'm']), expected, message);
        assert.equal(placeholders(message), null, message);
        // Every refusal of a plural has its sentence.
        const issue = messageIssue(message, ['n', 'm']);
        if (issue?.kind === 'plural') assert.match(pluralFlawText(issue.flaw), /^[A-Z“].{10,}\.$/, message);
    }
    for (const { message, arguments: names } of cases.accepted) {
        assert.deepEqual(placeholders(message), names, message);
        assert.equal(messageIssue(message, names), null, message);
    }
});

test('each refusal of a plural says what to change', () => {
    assert.match(pluralFlawText({ kind: 'missing_other' }), /needs the form “other”/);
    assert.match(pluralFlawText({ kind: 'twice', token: 'one' }), /“one” is there twice/);
    assert.match(pluralFlawText({ kind: 'selector', token: 'some' }), /“some” isn’t a form.*zero, one, two, few, many and other/);
    assert.match(pluralFlawText({ kind: 'selector', token: '' }), /^Name each form/);
    assert.match(pluralFlawText({ kind: 'branch', token: '=2' }), /=2 \{…\}/);
    assert.match(pluralFlawText({ kind: 'stray' }), /can’t have a \} in it/);
    assert.match(pluralFlawText({ kind: 'trailing' }), /a \} on its own after the plural/);
    assert.match(pluralFlawText({ kind: 'nested' }), /another plural/);
    assert.match(pluralFlawText({ kind: 'too_many' }), /12 forms/);
    assert.equal(pluralFlawText({ kind: 'padded', token: '=007' }), 'Write =7, not =007.');
    assert.equal(pluralFlawText({ kind: 'padded', token: '=00' }), 'Write =0, not =00.');
    for (const kind of ['keyword', 'placeholder', 'unclosed'] as const) assert.ok(pluralFlawText({ kind }).length > 20, kind);
});

test('a plural starts with the forms una-rs lists for the language', () => {
    assert.equal(pluralTemplate('count', ['one', 'few', 'many', 'other']), '{count, plural, one {#} few {#} many {#} other {#}}');
    assert.equal(pluralTemplate('count', ['one', 'other']), '{count, plural, one {#} other {#}}');
    assert.equal(pluralTemplate('n', ['other']), '{n, plural, other {#}}');
    // `other` is always there, whatever the list.
    assert.equal(pluralTemplate('n', []), '{n, plural, other {#}}');
    assert.equal(pluralTemplate('n', ['one']), '{n, plural, one {#} other {#}}');
    // Every template is a plural una-rs takes.
    for (const forms of [['one', 'few', 'many', 'other'], ['zero', 'one', 'two', 'few', 'many', 'other'], ['other'], []]) {
        assert.equal(messageIssue(pluralTemplate('count', forms), ['count']), null, forms.join(' '));
    }
});

test('a plural is offered for the arguments English counts by', () => {
    assert.deepEqual(pluralArguments('{count, plural, one {# new notification} other {# new notifications}} on {site}'), ['count']);
    assert.deepEqual(pluralArguments('{a, plural, other {x}} {b, plural, other {y}} {a, plural, other {z}}'), ['a', 'b']);
    assert.deepEqual(pluralArguments('Unread messages from {title}: {count}'), []);
    assert.deepEqual(pluralArguments('{count, plural, one {x}}'), []);
    assert.deepEqual(pluralArguments(null), []);
    assert.deepEqual(pluralArguments(''), []);
});

test('forms the language uses and a plural lacks are named', () => {
    const russian = ['one', 'few', 'many', 'other'];
    const english = '{count, plural, one {# file} other {# files}}';
    assert.deepEqual(missingForms(english, ['one', 'other'], 'en'), []);
    assert.deepEqual(missingForms(english, russian, 'ru'), [{ name: 'count', forms: ['few', 'many'] }]);
    assert.deepEqual(missingForms(english, ['other'], 'ja'), []);
    assert.deepEqual(missingForms('No plural, {count}', russian, 'ru'), []);
    // A broken plural is no plural: its refusal says what is wrong.
    assert.deepEqual(missingForms('{count, plural, one {x}}', russian, 'ru'), []);
    // The forms are the server's, whatever the browser thinks of the language.
    assert.deepEqual(missingForms(english, ['one', 'two', 'other'], 'qqq'), [{ name: 'count', forms: ['two'] }]);
    assert.deepEqual(missingForms(english, ['other'], 'ru'), []);
});

test('a form whose every number the plural names is not lacking', () => {
    // English's `one` is 1 alone.
    assert.deepEqual(missingForms('{n, plural, =1 {x} other {y}}', ['one', 'other'], 'en'), []);
    // French's `one` is 0 and 1.
    const french = ['one', 'many', 'other'];
    assert.deepEqual(missingForms('{n, plural, =0 {a} =1 {b} other {c}}', french, 'fr'), [{ name: 'n', forms: ['many'] }]);
    assert.deepEqual(missingForms('{n, plural, =0 {a} =1 {b} =1000000 {m} other {c}}', french, 'fr'), []);
    assert.deepEqual(missingForms('{n, plural, =1 {b} other {c}}', french, 'fr'), [{ name: 'n', forms: ['one', 'many'] }]);
    // Russian's `one` is 1, 21, 31 and on: `=1` doesn't cover it.
    assert.deepEqual(missingForms('{n, plural, =1 {x} few {a} many {b} other {y}}', ['one', 'few', 'many', 'other'], 'ru'), [{ name: 'n', forms: ['one'] }]);
    // A form the browser has no number for can't be told covered.
    assert.deepEqual(missingForms('{n, plural, =1 {x} other {y}}', ['one', 'other'], 'qqq'), [{ name: 'n', forms: ['one'] }]);
});

test('each plural is told of what it lacks, two for one argument too', () => {
    const message = '{n, plural, one {a} other {b}} and {n, plural, one {a} few {c} other {b}} and {m, plural, one {a} few {c} many {d} other {b}}';
    assert.deepEqual(missingForms(message, ['one', 'few', 'many', 'other'], 'ru'), [
        { name: 'n', forms: ['few', 'many'] },
        { name: 'n', forms: ['many'] },
    ]);
});

test('a plural is previewed for a number of each form', () => {
    const russian = '{count, plural, one {# файл} few {# файла} many {# файлов} other {# файла}} у {name}';
    assert.deepEqual(pluralPreview(russian, 'ru'), [
        { number: 0, text: '0 файлов у {name}' },
        { number: 1, text: '1 файл у {name}' },
        { number: 2, text: '2 файла у {name}' },
        { number: 5, text: '5 файлов у {name}' },
        { number: 21, text: '21 файл у {name}' },
    ]);
    assert.deepEqual(pluralPreview('{n, plural, =0 {None} =12 {A dozen} one {# item} other {# items}}', 'en'), [
        { number: 0, text: 'None' },
        { number: 1, text: '1 item' },
        { number: 2, text: '2 items' },
        { number: 12, text: 'A dozen' },
    ]);
    // Only the lines with a plural, each once, and every plural given the number.
    const letter = 'Hi {name},\n\n{a, plural, one {# day} other {# days}} and {b, plural, one {# night} other {# nights}}.\n\nBye\nIn {a, plural,\n one {# week}\n other {# weeks}}';
    assert.deepEqual(pluralPreview(letter, 'en')?.map((sample) => sample.text), ['0 days and 0 nights. … In 0 weeks', '1 day and 1 night. … In 1 week', '2 days and 2 nights. … In 2 weeks']);
    assert.equal(pluralPreview('Hello, {name}', 'en'), null);
    assert.equal(pluralPreview('{count, plural, one {x}}', 'en'), null);
    // A language without rules shows `other` and the numbers the message names.
    assert.deepEqual(pluralPreview('{n, plural, =1 {one} other {#}}', 'qqq'), [{ number: 0, text: '0' }, { number: 1, text: 'one' }]);
});

test('a preview shows every form before any number the message names', () => {
    // Arabic has six forms; with four exact numbers there are more than a preview holds.
    const arabic = '{n, plural, =4 {four} =5 {five} =6 {six} =7 {seven} zero {z} one {o} two {t} few {f} many {m} other {x}}';
    const preview = pluralPreview(arabic, 'ar') ?? [];
    assert.deepEqual(preview.map((sample) => sample.number), [0, 1, 2, 3, 4, 5, 11, 100]);
    assert.deepEqual(preview.map((sample) => sample.text), ['z', 'o', 't', 'f', 'four', 'five', 'm', 'x']);
    // Every form of the language is there.
    for (const form of ['z', 'o', 't', 'f', 'm', 'x']) assert.ok(preview.some((sample) => sample.text === form), form);
    // The second number of a form comes before the message's own, too.
    const russian = '{n, plural, =3 {a} =4 {b} =6 {c} =7 {d} =8 {e} =9 {f} one {o} few {w} many {m} other {x}}';
    assert.deepEqual(pluralPreview(russian, 'ru')?.map((sample) => sample.number), [0, 1, 2, 3, 4, 5, 6, 21]);
});

test('an argument goes in at the caret, or over the selection', () => {
    assert.deepEqual(insertAt('Hello, !', '{name}', 7, 7), { text: 'Hello, {name}!', caret: 13 });
    assert.deepEqual(insertAt('Hello, NAME!', '{name}', 7, 11), { text: 'Hello, {name}!', caret: 13 });
    assert.deepEqual(insertAt('', '{name}', 0, 0), { text: '{name}', caret: 6 });
    // Out-of-range positions are brought inside the text.
    assert.deepEqual(insertAt('abc', '{x}', 9, 2), { text: 'abc{x}', caret: 6 });
});

test('a name is 1 to 60 characters, none of them a control or an invisible one', () => {
    assert.equal(nameIssue('Français'), null);
    assert.equal(nameIssue('  العربية (مصر)  '), null);
    assert.equal(nameIssue('x'.repeat(60)), null);
    assert.equal(nameIssue('😀'.repeat(60)), null, 'characters are counted, not their halves');
    assert.equal(nameIssue(''), 'length');
    assert.equal(nameIssue('   '), 'length');
    assert.equal(nameIssue('x'.repeat(61)), 'length');
    assert.equal(nameIssue('Fran\u0007çais'), 'characters');
    assert.equal(nameIssue('Fran\u200Bçais'), 'characters', 'a zero-width space');
    assert.equal(nameIssue('\u202EEnglish'), 'characters', 'a direction override');
});

test('a file larger than a request may be is refused by its size', () => {
    assert.equal(sizeIssue(0), null);
    assert.equal(sizeIssue(MAX_FILE_BYTES), null);
    assert.deepEqual(sizeIssue(MAX_FILE_BYTES + 1), { kind: 'too_large', bytes: MAX_FILE_BYTES + 1 });
    assert.match(fileIssueText({ kind: 'too_large', bytes: 3.5 * 1024 * 1024 }), /3\.5 MB.*2 MB/);
});

test('a translator’s file is one object of key to text', () => {
    const read = readEntries('{"page.home": "Home", "custom.motto": "Onwards"}');
    assert.ok('entries' in read);
    assert.equal(read.count, 2);
    assert.deepEqual({ ...read.entries }, { 'page.home': 'Home', 'custom.motto': 'Onwards' });
    assert.deepEqual(readEntries('not json'), { issue: { kind: 'not_json' } });
    assert.deepEqual(readEntries(''), { issue: { kind: 'not_json' } });
    for (const text of ['[]', '"text"', '3', 'null', '["a"]']) assert.deepEqual(readEntries(text), { issue: { kind: 'not_an_object' } }, text);
    assert.deepEqual(readEntries('{}'), { issue: { kind: 'empty' } });
    assert.deepEqual(readEntries('{"a": "A", "b": 2}'), { issue: { kind: 'not_text', key: 'b' } });
    assert.deepEqual(readEntries('{"a": {"nested": "x"}}'), { issue: { kind: 'not_text', key: 'a' } });
    assert.deepEqual(readEntries('{"a": null}'), { issue: { kind: 'not_text', key: 'a' } });
});

test('a file holds 5,000 messages at most', () => {
    const many = (n: number) => JSON.stringify(Object.fromEntries(Array.from({ length: n }, (_, i) => [`custom.k${i}`, 'x'])));
    const full = readEntries(many(5000));
    assert.ok('entries' in full);
    assert.equal(full.count, 5000);
    assert.deepEqual(readEntries(many(5001)), { issue: { kind: 'too_many', count: 5001 } });
});

test('a key named `__proto__` reaches the server like any other', () => {
    const read = readEntries('{"__proto__": "x", "constructor": "y", "page.home": "Home"}');
    assert.ok('entries' in read);
    assert.equal(read.count, 3);
    assert.deepEqual(Object.keys(read.entries), ['__proto__', 'constructor', 'page.home']);
    assert.equal(Object.getPrototypeOf(read.entries), null);
    // What is sent names it too.
    assert.deepEqual(Object.keys(JSON.parse(JSON.stringify(read.entries))).length, 3);
    assert.ok(JSON.stringify(read.entries).includes('"__proto__":"x"'));
    // Its value is checked like any other's.
    assert.deepEqual(readEntries('{"__proto__": {"polluted": true}}'), { issue: { kind: 'not_text', key: '__proto__' } });
    assert.equal(({} as Record<string, unknown>).polluted, undefined);
});

test('refusals of the whole file are told from those of its entries', () => {
    const refusals = [
        { field: 'page.home', code: 'unknown_argument', message: 'm' },
        { field: 'custom', code: 'too_many', message: 'm' },
        { field: 'messages', code: 'too_many_entries', message: 'm' },
        { field: 'locale', code: 'unserved_locale', message: 'm' },
        // An entry whose key is a word the server also uses as a field.
        { field: 'custom', code: 'unknown_key', message: 'm' },
        { field: 'messages', code: 'required', message: 'm' },
    ];
    const { whole, entries } = splitRefusals(refusals);
    assert.deepEqual(whole.map((r) => r.code), ['too_many', 'too_many_entries', 'unserved_locale']);
    assert.deepEqual(entries.map((r) => [r.field, r.code]), [['page.home', 'unknown_argument'], ['custom', 'unknown_key'], ['messages', 'required']]);
    assert.deepEqual(splitRefusals([]), { whole: [], entries: [] });
});
