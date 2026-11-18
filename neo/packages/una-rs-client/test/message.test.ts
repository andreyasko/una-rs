// The message format as una-rs reads it. `message-cases.json` is the table
// una-rs's own tests read too (`crates/una-kernel/src/i18n/message.rs`), so
// the server and this file can't come to read a message differently.
import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { formatMessage, messageArguments, messagePlurals, pluralCategory, pluralExamples, type MessageFlaw } from '../src/message.ts';

type Cases = {
    render: { language: string | null; message: string; args: Record<string, string>; text: string }[];
    refused: { message: string; flaw: string; token?: string }[];
    accepted: { message: string; arguments: string[] }[];
};
const cases: Cases = createRequire(import.meta.url)('./message-cases.json');

// First, while no rules are kept yet: the count below is of this test's own.
test('the rules of 256 languages are kept, and the next starts over', () => {
    const real = Intl.PluralRules.supportedLocalesOf;
    const asked: string[] = [];
    Intl.PluralRules.supportedLocalesOf = function (locales, options) {
        asked.push(String(Array.isArray(locales) ? locales[0] : locales));
        return real.call(Intl.PluralRules, locales, options);
    } as typeof real;
    try {
        assert.equal(pluralCategory('ru', '21'), 'one');
        assert.deepEqual(asked, ['ru']);
        // Kept: not asked for again, whatever the tag's case.
        assert.equal(pluralCategory('RU', '2'), 'few');
        assert.deepEqual(asked, ['ru']);
        for (let n = 1; n < 256; n += 1) pluralCategory(`qa${n}`, '1');
        const filled = asked.length;
        assert.equal(pluralCategory('ru', '5'), 'many');
        assert.equal(asked.length, filled, 'ru is still kept with 256 languages');
        // One more, and what was kept goes.
        pluralCategory('qb', '1');
        const after = asked.length;
        assert.equal(pluralCategory('ru', '21'), 'one');
        assert.deepEqual(asked.slice(after), ['ru']);
    } finally {
        Intl.PluralRules.supportedLocalesOf = real;
    }
});

test('messages render as the shared cases say', () => {
    assert.ok(cases.render.length > 100);
    for (const { language, message, args, text } of cases.render) {
        assert.equal(formatMessage(message, args, language ?? undefined), text, JSON.stringify({ language, message, args }));
    }
});

test('messages are refused as the shared cases say', () => {
    assert.ok(cases.refused.length > 40);
    for (const { message, flaw, token } of cases.refused) {
        const expected: MessageFlaw = flaw === 'broken' ? { kind: 'placeholder' } : { kind: 'plural', flaw: (token === undefined ? { kind: flaw } : { kind: flaw, token }) as never };
        assert.deepEqual(messageArguments(message), { flaw: expected }, message);
        // Refused, but rendered all the same.
        assert.equal(typeof formatMessage(message, { n: 1, m: 2 }, 'ru'), 'string');
    }
    for (const { message, arguments: names } of cases.accepted) assert.deepEqual(messageArguments(message), { names }, message);
});

test('a number is its digits', () => {
    const russian = '{count, plural, one {# файл} few {# файла} many {# файлов} other {# файла}}';
    assert.equal(formatMessage(russian, { count: 21 }, 'ru'), '21 файл');
    assert.equal(formatMessage(russian, { count: 0 }, 'ru'), '0 файлов');
    assert.equal(formatMessage(russian, { count: 1.5 }, 'ru'), '1.5 файла');
    assert.equal(formatMessage(russian, { count: -1 }, 'ru'), '-1 файла');
    assert.equal(formatMessage(russian, { count: 1e21 }, 'ru'), '1e+21 файла');
    assert.equal(formatMessage('{n, plural, =0 {none} other {#}}', { n: 0 }), 'none');
    // Only the arguments given count, not what every object has.
    assert.equal(formatMessage('{constructor, plural, other {#}} {toString}'), '{constructor, plural, other {#}} {toString}');
});

test('a language is tried by its base language, never by the runtime’s own', () => {
    // No runtime reads this tag: Russian's rules, by its language.
    assert.throws(() => Intl.PluralRules.supportedLocalesOf(['ru-1-2-3-4']), RangeError);
    assert.equal(pluralCategory('ru-1-2-3-4', '1'), 'one');
    assert.equal(pluralCategory('ru-1-2-3-4', '5'), 'many');
    assert.equal(pluralCategory('ru_UA', '1'), 'one');
    // A language the runtime has no rules for is `other`, whatever the runtime's default.
    assert.deepEqual(Intl.PluralRules.supportedLocalesOf(['qqq-zz']), []);
    for (const tag of ['qqq', 'qqq-zz', 'not a tag', '', '-ru']) {
        assert.equal(pluralCategory(tag, '1'), 'other', tag);
        assert.deepEqual(pluralExamples(tag), [{ category: 'other', numbers: [1] }], tag);
    }
    // Only 1 to 18 digits are a number.
    assert.equal(pluralCategory('ru', '1.0'), 'other');
    assert.equal(pluralCategory('ru', '1000000000000000001'), 'other');
    assert.equal(pluralCategory('ru', '100000000000000001'), 'one');
});

test('a language’s forms come with numbers that take them', () => {
    assert.deepEqual(pluralExamples('ru'), [
        { category: 'one', numbers: [1, 21] },
        { category: 'few', numbers: [2] },
        { category: 'many', numbers: [5] },
    ]);
    assert.deepEqual(pluralExamples('en'), [
        { category: 'one', numbers: [1] },
        { category: 'other', numbers: [2] },
    ]);
    assert.deepEqual(pluralExamples('ja'), [{ category: 'other', numbers: [1] }]);
    assert.deepEqual(pluralExamples('fr').map((form) => [form.category, form.numbers[0]]), [['one', 1], ['many', 1000000], ['other', 2]]);
    assert.deepEqual(pluralExamples('ar').map((form) => form.category), ['zero', 'one', 'two', 'few', 'many', 'other']);
    // Arabic's `zero` is 0 alone.
    assert.deepEqual(pluralExamples('ar')[0], { category: 'zero', numbers: [0] });
});

test('a message’s plurals are those una-rs would read as one', () => {
    const message = '{a} has {count, plural, =0 {none} one {# file for {who}} other {# files}} and {n, plural, other {x}}';
    assert.deepEqual(
        messagePlurals(message).map((plural) => [plural.name, plural.start, plural.raw.length, plural.branches.map((b) => b.selector)]),
        [['count', 8, 65, ['=0', 'one', 'other']], ['n', 78, 22, ['other']]],
    );
    assert.deepEqual(messagePlurals(message)[0]?.branches[0], { selector: '=0', exact: 0, category: null, text: 'none' });
    assert.deepEqual(messagePlurals('{count} plural {{count, plural, other {x}}'), []);
    assert.deepEqual(messagePlurals('{count, plural, one {x}}'), []);
    assert.deepEqual(messagePlurals('No such word'), []);
});
