import test from 'node:test';
import assert from 'node:assert/strict';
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
