import test from 'node:test';
import assert from 'node:assert/strict';
import {
    MAX_FILE_BYTES,
    fileIssueText,
    insertAt,
    isCustomName,
    messageIssue,
    nameIssue,
    normalizeTag,
    ownName,
    placeholders,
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
