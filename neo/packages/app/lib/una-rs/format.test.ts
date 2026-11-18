import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { format, plain, plainCatalog } from './format.ts';

test('arguments are filled in by name', () => {
    assert.equal(format('Hello, {name}!', { name: 'Ada' }), 'Hello, Ada!');
    assert.equal(format('{count} of {total}', { count: 2, total: 10 }), '2 of 10');
    assert.equal(format('{name} and {name}', { name: 'Ada' }), 'Ada and Ada');
    assert.equal(format('No arguments'), 'No arguments');
    assert.equal(format('', { name: 'Ada' }), '');
});

test('a doubled opening brace is a brace itself', () => {
    assert.equal(format('Write {{name} as it is', { name: 'Ada' }), 'Write {name} as it is');
    assert.equal(format('{{'), '{');
    assert.equal(format('{{{name}', { name: 'Ada' }), '{Ada');
    assert.equal(format('a {{ b {{ c'), 'a { b { c');
});

test('a closing brace alone or doubled is only itself', () => {
    assert.equal(format('a } b'), 'a } b');
    assert.equal(format('a }} b'), 'a }} b');
    assert.equal(format('{{name}}', { name: 'Ada' }), '{name}}');
    assert.equal(format('{name}}', { name: 'Ada' }), 'Ada}');
});

test('what can’t be filled in stays as written', () => {
    assert.equal(format('Hello, {name}!'), 'Hello, {name}!');
    assert.equal(format('Hello, {name}!', { other: 'x' }), 'Hello, {name}!');
    assert.equal(format('Hello, {name', { name: 'Ada' }), 'Hello, {name');
    assert.equal(format('{} and { name }', { name: 'Ada' }), '{} and { name }');
    // Only the arguments given count, not what every object has.
    assert.equal(format('{constructor} {toString}'), '{constructor} {toString}');
});

test('a value is not read again for arguments', () => {
    assert.equal(format('{a} {b}', { a: '{b}', b: '{{' }), '{b} {{');
});

test('a message read without arguments shows a brace for the escape', () => {
    assert.equal(plain('Sign in'), 'Sign in');
    assert.equal(plain('Use {{ and } in a title'), 'Use { and } in a title');
    assert.equal(plain('{{{{'), '{{');
    // What would be filled in is left as written, as it was before.
    assert.equal(plain('Hello, {name}!'), 'Hello, {name}!');
    assert.equal(plain('{{name}} for {name}'), '{name}} for {name}');
});

test('a catalog for reading has every message plain', () => {
    const messages = { 'page.home': 'Home', 'custom.braces': 'Braces: {{ }', 'greet': 'Hello, {name}!' };
    const read = plainCatalog(messages);
    assert.deepEqual(read, { 'page.home': 'Home', 'custom.braces': 'Braces: { }', 'greet': 'Hello, {name}!' });
    // The catalog as una-rs sent it is left alone, for `format`.
    assert.equal(messages['custom.braces'], 'Braces: {{ }');
    // Asked again, the same object: nothing that depends on it changes.
    assert.equal(plainCatalog(messages), read);
});

test('a catalog without an escape is itself', () => {
    const messages = { 'page.home': 'Home', 'greet': 'Hello, {name}!' };
    assert.equal(plainCatalog(messages), messages);
    const empty = {};
    assert.equal(plainCatalog(empty), empty);
});

// The cases una-rs's own tests read (`crates/una-kernel/src/i18n/message.rs`)
// and `una-rs-client`'s: the same messages and values, the same text.
const cases: { render: { language: string | null; message: string; args: Record<string, string>; text: string }[] } = createRequire(import.meta.url)(
    '../../../una-rs-client/test/message-cases.json',
);

const ITEMS_EN = '{count, plural, one {# item} other {# items}}';
const ITEMS_RU = '{count, plural, one {# файл} few {# файла} many {# файлов} other {# файла}}';

test('messages are filled in as una-rs fills them in', () => {
    assert.ok(cases.render.length > 100);
    for (const { language, message, args, text } of cases.render) {
        assert.equal(format(message, args, language ?? undefined), text, JSON.stringify({ language, message, args }));
    }
});

test('a plural takes the form its number has in the language given', () => {
    assert.equal(format(ITEMS_EN, { count: 1 }, 'en'), '1 item');
    assert.equal(format(ITEMS_EN, { count: 21 }, 'en'), '21 items');
    assert.equal(format(ITEMS_RU, { count: 21 }, 'ru'), '21 файл');
    assert.equal(format(ITEMS_RU, { count: 22 }, 'ru'), '22 файла');
    assert.equal(format(ITEMS_RU, { count: 25 }, 'ru'), '25 файлов');
    // The language is the message's: English's words by Russian's rules read wrong.
    assert.equal(format(ITEMS_EN, { count: 21 }, 'ru'), '21 item');
});

test('without a language only an exact number is chosen', () => {
    const message = '{n, plural, =0 {none} one {# item} other {# items}}';
    assert.equal(format(message, { n: 0 }), 'none');
    assert.equal(format(message, { n: 1 }), '1 items');
    assert.equal(format(message, { n: 1 }, undefined), '1 items');
});

test('a plural without a value stays as written, read plain too', () => {
    assert.equal(format(ITEMS_EN, {}, 'en'), ITEMS_EN);
    // Read without arguments, the escape outside it is a brace as before.
    assert.equal(plain(ITEMS_EN), ITEMS_EN);
    assert.equal(plain('A {{ {n, plural, other {{{ #}} B'), 'A { {n, plural, other {{{ #}} B');
    const messages = { count: 'A {{ ' + ITEMS_EN, items: ITEMS_EN };
    assert.deepEqual(plainCatalog(messages), { count: 'A { ' + ITEMS_EN, items: ITEMS_EN });
});
